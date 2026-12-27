//! CSV and JSON: import, export and round trips through Parquet.

#![allow(clippy::unwrap_used)] // Tests.

use veta_core::arrow::datatypes::DataType;
use veta_core::convert::{CsvExportOptions, CsvOptions};
use veta_core::display::{format_batch, type_name};
use veta_core::error::ErrorCode;
use veta_core::transforms::cast::{Cast, CastOptions, OnError};
use veta_core::{DataFrame, WriterSettings, read_csv, read_json, read_parquet};
use veta_testkit::{TempDir, fixtures};

const CSV: &str = "id,name,score,flag\n1,Ann,1.5,true\n2,\"Smith, Bo\",,false\n3,Cé,-2.25,\n";

fn all(frame: &DataFrame) -> Vec<Vec<Option<String>>> {
    format_batch(&frame.rows(0..frame.num_rows().unwrap()).unwrap()).unwrap()
}

fn types(frame: &DataFrame) -> Vec<String> {
    frame
        .schema()
        .fields()
        .iter()
        .map(|f| type_name(f.data_type()))
        .collect()
}

/// Casts to `types`, reading numbers with `decimal`.
fn casts(types: &[(&str, DataType)], decimal: char, on_error: OnError) -> Vec<Cast> {
    let options = CastOptions {
        decimal,
        on_error,
        ..CastOptions::default()
    };
    types
        .iter()
        .map(|(column, to)| Cast::new(column, to.clone(), &options))
        .collect()
}

#[test]
fn csv_round_trips_as_text_and_with_types() {
    let dir = TempDir::new();
    let path = dir.join("in.csv");
    std::fs::write(&path, CSV).unwrap();
    let text = read_csv(&path, CsvOptions::default()).unwrap();
    assert_eq!(types(&text), ["string"; 4]);
    assert_eq!(text.num_rows().unwrap(), 3);
    assert_eq!(all(&text)[1][1].as_deref(), Some("Smith, Bo"));
    assert_eq!(all(&text)[1][2], None);
    let wanted = [
        ("id", DataType::Int64),
        ("score", DataType::Float64),
        ("flag", DataType::Boolean),
    ];
    let typed = text
        .cast_columns(casts(&wanted, '.', OnError::Fail))
        .unwrap();
    assert_eq!(types(&typed), ["int64", "string", "float64", "bool"]);

    for frame in [text, typed] {
        let out = dir.join("out.csv");
        frame.write_csv(&out, CsvExportOptions::default()).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), CSV);
    }
}

#[test]
fn csv_with_semicolons_and_decimal_commas() {
    let dir = TempDir::new();
    let path = dir.join("eu.csv");
    std::fs::write(&path, "a;b\n1,5;x\n-2,25;y\n").unwrap();
    let options = CsvOptions {
        delimiter: b';',
        ..CsvOptions::default()
    };
    let frame = read_csv(&path, options)
        .unwrap()
        .cast_columns(casts(&[("a", DataType::Float64)], ',', OnError::Fail))
        .unwrap();
    assert_eq!(all(&frame)[1][0].as_deref(), Some("-2.25"));
    let out = dir.join("eu-out.csv");
    let options = CsvExportOptions {
        delimiter: b';',
        decimal: ',',
        ..CsvExportOptions::default()
    };
    frame.write_csv(&out, options).unwrap();
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "a;b\n1,5;x\n-2,25;y\n"
    );
}

#[test]
fn several_columns_convert_in_one_step() {
    let dir = TempDir::new();
    let path = dir.join("bad.csv");
    std::fs::write(&path, "n,m,s\n1,2,a\nx,3,b\n4,y,c\n5,6,d\n").unwrap();
    let text = read_csv(&path, CsvOptions::default()).unwrap();
    let numbers = [("m", DataType::Int64), ("n", DataType::Int64)];
    let to = |on_error| casts(&numbers, '.', on_error);
    let names = |frame: &DataFrame| -> Vec<String> {
        let schema = frame.schema();
        schema.fields().iter().map(|f| f.name().clone()).collect()
    };
    for on_error in [OnError::Null, OnError::Fail, OnError::ErrorColumn] {
        let failures = text.cast_failures(&to(on_error)).unwrap();
        assert_eq!(failures, [1, 1], "whatever happens to them");
    }

    // Error columns stand next to theirs, lazy or not.
    for frame in [text.clone(), text.lazy()] {
        let kept = frame.cast_columns(to(OnError::ErrorColumn)).unwrap();
        assert_eq!(names(&kept), ["n", "n errors", "m", "m errors", "s"]);
        let cells = all(&kept);
        assert_eq!((&cells[1][0], cells[1][1].as_deref()), (&None, Some("x")));
        assert_eq!((&cells[2][2], cells[2][3].as_deref()), (&None, Some("y")));
        assert_eq!(cells[3][4].as_deref(), Some("d"));
        // One column alone.
        let errors = kept.column("m errors").unwrap();
        assert_eq!(errors.count_values().unwrap(), 1);
    }

    // Each column has its own options: one that fails breaks the step.
    let stops = text.cast_columns(to(OnError::Fail)).unwrap_err();
    assert!(stops.to_string().contains("\"x\" in column n"), "{stops}");
    let mut mixed = to(OnError::ErrorColumn);
    mixed.push(Cast::new(
        "s",
        DataType::Utf8,
        &CastOptions {
            on_error: OnError::Fail,
            ..CastOptions::default()
        },
    ));
    let mixed = text.cast_columns(mixed).unwrap();
    assert_eq!(names(&mixed), ["n", "n errors", "m", "m errors", "s"]);
    assert_eq!(all(&mixed)[2][3].as_deref(), Some("y"));
    assert_eq!(all(&mixed)[2][4].as_deref(), Some("c"));

    // Checked: no column, one listed twice, one that isn't there.
    let twice = [("n", DataType::Int64), ("n", DataType::Float64)];
    let gone = [("z", DataType::Int64)];
    let code = |casts| match text.cast_columns(casts) {
        Err(veta_core::Error::Invalid(e)) => Some(e.code),
        _ => None,
    };
    assert_eq!(code(vec![]), Some(ErrorCode::CastNoColumns));
    for (wrong, expected) in [
        (&twice[..], ErrorCode::ColumnTwice),
        (&gone[..], ErrorCode::ColumnNotFound),
    ] {
        assert_eq!(code(casts(wrong, '.', OnError::Null)), Some(expected));
    }
}

#[test]
fn json_round_trips_through_parquet() {
    let dir = TempDir::new();
    let path = dir.join("mixed.parquet");
    fixtures::mixed_settings(&path);
    let frame = read_parquet(&path, false).unwrap();
    for (name, lines) in [("rows.jsonl", true), ("rows.json", false)] {
        let out = dir.join(name);
        match lines {
            true => frame.write_ndjson(&out),
            false => frame.write_json(&out),
        }
        .unwrap();
        let imported = read_json(&out).unwrap();
        assert_eq!(imported.num_rows().unwrap(), frame.num_rows().unwrap());
        assert_eq!(all(&imported), all(&frame), "{name}");

        // And on to Parquet and back.
        let parquet = dir.join(format!("{name}.parquet").as_str());
        imported
            .write_parquet(&parquet, &WriterSettings::default())
            .unwrap();
        let saved = read_parquet(&parquet, false).unwrap();
        assert_eq!(all(&saved), all(&frame), "{name} saved");
    }
}

#[test]
fn nested_values_export_as_json() {
    let dir = TempDir::new();
    let path = dir.join("nested.parquet");
    fixtures::nested(&path);
    let frame = read_parquet(&path, false).unwrap();
    let out = dir.join("nested.jsonl");
    frame.write_ndjson(&out).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(first["point"]["x"], 1);
    assert_eq!(first["tags"][1], "b");
    let imported = read_json(&out).unwrap();
    assert_eq!(imported.num_rows().unwrap(), frame.num_rows().unwrap());
}

#[test]
fn nested_values_export_to_csv_as_json_text() {
    let dir = TempDir::new();
    let path = dir.join("nested.parquet");
    fixtures::nested(&path);
    let frame = read_parquet(&path, false).unwrap();
    let out = dir.join("nested.csv");
    frame.write_csv(&out, CsvExportOptions::default()).unwrap();
    let back = read_csv(&out, CsvOptions::default()).unwrap();
    let cells = format_batch(&back.rows(0..1).unwrap()).unwrap();
    let column = |name: &str| back.schema().index_of(name).unwrap();
    let point: serde_json::Value =
        serde_json::from_str(cells[0][column("point")].as_deref().unwrap()).unwrap();
    assert_eq!(point["x"], 1);
    let tags: serde_json::Value =
        serde_json::from_str(cells[0][column("tags")].as_deref().unwrap()).unwrap();
    assert_eq!(tags[1], "b");
}
