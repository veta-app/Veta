//! Unusual files: deep nesting, no rows, no columns.

#![allow(clippy::unwrap_used)] // Tests.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use parquet::arrow::ArrowWriter;
use veta_core::arrow::array::{ArrayRef, Int64Array, RecordBatch, StringArray};
use veta_core::arrow::datatypes::{DataType, Field, Fields, Schema};
use veta_core::arrow::json::ReaderBuilder;
use veta_core::display::{format_batch, value_json};
use veta_core::expr::parse;
use veta_core::values::parse_value;
use veta_core::{CsvExportOptions, DataFrame, WriterSettings, clipboard, read_parquet};
use veta_testkit::TempDir;

fn write(path: &Path, batch: &RecordBatch) {
    let mut writer =
        ArrowWriter::try_new(File::create(path).unwrap(), batch.schema(), None).unwrap();
    writer.write(batch).unwrap();
    writer.close().unwrap();
}

/// The file read into memory, and read when needed.
fn both(path: &Path) -> Vec<DataFrame> {
    [false, true]
        .into_iter()
        .map(|lazy| read_parquet(path, lazy).unwrap())
        .collect()
}

fn save(frame: &DataFrame, path: &Path) -> DataFrame {
    frame
        .write_parquet(path, &WriterSettings::default())
        .unwrap();
    read_parquet(path, false).unwrap()
}

/// `deep: struct<items: list<struct<tags: list<string>, owner: struct<name: string>>>>`.
fn deep_schema() -> Arc<Schema> {
    let owner = DataType::Struct(Fields::from(vec![Field::new("name", DataType::Utf8, true)]));
    let tags = DataType::List(Arc::new(Field::new("item", DataType::Utf8, true)));
    let item = DataType::Struct(Fields::from(vec![
        Field::new("tags", tags, true),
        Field::new("owner", owner, true),
    ]));
    let items = DataType::List(Arc::new(Field::new("item", item, true)));
    let deep = DataType::Struct(Fields::from(vec![Field::new("items", items, true)]));
    Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("deep", deep, true),
    ]))
}

#[test]
fn deeply_nested_values_read_edit_and_save() {
    let dir = TempDir::new();
    let path = dir.join("deep.parquet");
    let rows = r#"{"id": 1, "deep": {"items": [{"tags": ["a", "b"], "owner": {"name": "Ann"}}]}}
{"id": 2, "deep": {"items": []}}
{"id": 3, "deep": null}
"#;
    let batch = ReaderBuilder::new(deep_schema())
        .build(rows.as_bytes())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    write(&path, &batch);

    for frame in both(&path) {
        let json = |frame: &DataFrame, row| {
            value_json(frame.rows(row..row + 1).unwrap().column(1).as_ref(), 0).unwrap()
        };
        assert_eq!(
            json(&frame, 0).as_deref(),
            Some(r#"{"items":[{"tags":["a","b"],"owner":{"name":"Ann"}}]}"#)
        );
        assert_eq!(json(&frame, 2), None);
        // Edit the innermost list through the cell's JSON.
        let value = r#"{"items": [{"tags": ["c"], "owner": {"name": "Bo"}}]}"#;
        let value = parse_value(Some(value), &deep_schema().field(1).data_type().clone()).unwrap();
        let frame = frame.set(2, "deep", value).unwrap();
        let saved = save(&frame, &dir.join("deep-out.parquet"));
        assert_eq!(
            json(&saved, 2).as_deref(),
            Some(r#"{"items":[{"tags":["c"],"owner":{"name":"Bo"}}]}"#)
        );
        // Expanding every struct level stops at the list.
        let expanded = frame.unnest_all("deep").unwrap();
        assert_eq!(expanded.columns(), ["id", "deep.items"]);
    }
}

#[test]
fn file_without_rows() {
    let dir = TempDir::new();
    let path = dir.join("empty.parquet");
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, true),
        Field::new("name", DataType::Utf8, true),
    ]));
    let columns: Vec<ArrayRef> = vec![
        Arc::new(Int64Array::from(Vec::<i64>::new())),
        Arc::new(StringArray::from(Vec::<String>::new())),
    ];
    write(&path, &RecordBatch::try_new(schema, columns).unwrap());

    for frame in both(&path) {
        assert_eq!(frame.num_rows().unwrap(), 0);
        assert_eq!(frame.num_columns(), 2);
        assert_eq!(frame.head(10).unwrap().num_rows(), 0);
        let frame = frame
            .insert_rows(0, 1)
            .unwrap()
            .set(0, "name", "x")
            .unwrap();
        let saved = save(&frame, &dir.join("filled.parquet"));
        let cells = format_batch(&saved.head(1).unwrap()).unwrap();
        assert_eq!(cells, [[None, Some("x".to_owned())]]);
    }
}

#[test]
fn file_without_columns() {
    let dir = TempDir::new();
    let path = dir.join("no-columns.parquet");
    let schema = Arc::new(Schema::empty());
    let batch = RecordBatch::new_empty(schema);
    write(&path, &batch);

    for frame in both(&path) {
        assert_eq!(frame.num_columns(), 0);
        assert_eq!(frame.num_rows().unwrap(), 0);
        let frame = frame
            .insert_column("n", DataType::Int64, 0)
            .unwrap()
            .insert_rows(0, 2)
            .unwrap();
        let saved = save(&frame, &dir.join("one-column.parquet"));
        assert_eq!(saved.num_rows().unwrap(), 2);
        assert_eq!(saved.columns(), ["n"]);
    }
}

/// The logical type of `column` in the Parquet file at `path`.
fn logical_type(path: &Path, column: &str) -> Option<parquet::basic::LogicalType> {
    let reader = parquet::file::reader::SerializedFileReader::new(File::open(path).unwrap());
    let metadata = parquet::file::reader::FileReader::metadata(&reader.unwrap()).clone();
    let schema = metadata.file_metadata().schema_descr();
    (0..schema.num_columns())
        .map(|i| schema.column(i))
        .find(|c| c.path().string() == column)
        .unwrap()
        .logical_type_ref()
        .cloned()
}

#[test]
fn uuid_columns_stay_uuid_after_an_edit() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/scenarios/files/from-duckdb.parquet");
    let uuid = Some(parquet::basic::LogicalType::Uuid);
    assert_eq!(logical_type(&source, "uid"), uuid);
    let dir = TempDir::new();
    for (i, frame) in both(&source).into_iter().enumerate() {
        let path = dir.join(&format!("{i}.parquet"));
        let edited = frame.set_text(0, "id", Some("10")).unwrap();
        let read = save(&edited, &path);
        assert_eq!(logical_type(&path, "uid"), uuid);
        let again = dir.join(&format!("{i}-again.parquet"));
        save(&read, &again);
        assert_eq!(logical_type(&again, "uid"), uuid, "kept on a second save");
    }
}

#[test]
fn uuids_are_shown_and_typed_with_dashes() {
    const UUID: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
    const OTHER: &str = "11111111-2222-3333-4444-555555555555";
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/scenarios/files/from-duckdb.parquet");
    let dir = TempDir::new();
    for frame in both(&source) {
        let schema = frame.schema();
        let uid = schema.index_of("uid").unwrap();
        let shown = |f: &DataFrame, row: usize| {
            format_batch(&f.rows(row..row + 1).unwrap()).unwrap()[0][uid].clone()
        };
        assert_eq!(shown(&frame, 0).as_deref(), Some(UUID));
        assert_eq!(shown(&frame, 2), None);

        // Typed and pasted, with or without the dashes.
        let set = frame.set_text(1, "uid", Some(OTHER)).unwrap();
        assert_eq!(shown(&set, 1).as_deref(), Some(OTHER));
        let digits = Some(OTHER.replace('-', ""));
        let pasted = frame.paste(2, uid, &[vec![digits]]).unwrap();
        assert_eq!(shown(&pasted, 2).as_deref(), Some(OTHER));
        let error = frame.set_text(1, "uid", Some("abc")).unwrap_err();
        assert!(error.to_string().contains("uuid"), "{error}");

        // Copied and exported.
        let copied = clipboard::copy_text(&frame, 0..1, uid..uid + 1, false).unwrap();
        assert_eq!(copied.trim_end(), UUID);
        let copied = clipboard::copy_value(&frame, 0, uid, &[]).unwrap();
        assert_eq!(copied.trim_end(), UUID);
        let files = ["u.csv", "u.ndjson", "u.json"].map(|name| dir.join(name));
        frame
            .write_csv(&files[0], CsvExportOptions::default())
            .unwrap();
        frame.write_ndjson(&files[1]).unwrap();
        frame.write_json(&files[2]).unwrap();
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains(UUID), "{text}");
        }

        // Compared with text.
        for (condition, rows) in [
            (format!("[uid] = \"{UUID}\""), 1),
            (format!("[uid] = \"{}\"", UUID.replace('-', "")), 1),
            (format!("[uid] <> \"{UUID}\""), 2),
            ("[uid] = \"abc\"".to_owned(), 0),
            (format!("[uid] > \"{OTHER}\""), 2),
        ] {
            let kept = frame.filter(parse(&condition, &schema).unwrap()).unwrap();
            assert_eq!(kept.num_rows().unwrap(), rows, "{condition}");
        }
    }
}

/// The physical type of `column` in the Parquet file at `path`.
fn physical_type(path: &Path, column: &str) -> parquet::basic::Type {
    let reader = parquet::file::reader::SerializedFileReader::new(File::open(path).unwrap());
    let metadata = parquet::file::reader::FileReader::metadata(&reader.unwrap()).clone();
    let schema = metadata.file_metadata().schema_descr();
    (0..schema.num_columns())
        .map(|i| schema.column(i))
        .find(|c| c.path().string() == column)
        .unwrap()
        .physical_type()
}

#[test]
fn int96_timestamps_are_saved_as_microseconds() {
    use parquet::basic::{LogicalType, TimeUnit, Type};
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scenarios/files/legacy.parquet");
    assert_eq!(physical_type(&source, "seen"), Type::INT96);
    let dir = TempDir::new();
    for (i, frame) in both(&source).into_iter().enumerate() {
        assert_eq!(
            frame.schema().field_with_name("seen").unwrap().data_type(),
            &DataType::Timestamp(veta_core::arrow::datatypes::TimeUnit::Microsecond, None)
        );
        let path = dir.join(&format!("{i}.parquet"));
        let read = save(&frame, &path);
        assert_eq!(physical_type(&path, "seen"), Type::INT64);
        assert!(matches!(
            logical_type(&path, "seen"),
            Some(LogicalType::Timestamp(t)) if t.unit == TimeUnit::MICROS
        ));
        assert_eq!(
            format_batch(&read.head(10).unwrap()).unwrap(),
            format_batch(&frame.head(10).unwrap()).unwrap()
        );
    }
}
