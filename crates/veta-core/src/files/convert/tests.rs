//! Tests for CSV and JSON import and export.

use super::*;
use crate::DataFrame;
use crate::display::format_batch;
use crate::transforms::cast::OnError;
use veta_testkit::TempDir;

fn cells(frame: &DataFrame) -> Vec<Vec<Option<String>>> {
    format_batch(&frame.rows(0..frame.num_rows().unwrap()).unwrap()).unwrap()
}

fn types(frame: &DataFrame) -> Vec<DataType> {
    frame
        .schema()
        .fields()
        .iter()
        .map(|f| f.data_type().clone())
        .collect()
}

/// A CSV file with its columns converted to the types they seem to have,
/// as the app imports it.
fn import_csv(path: &Path, options: &CsvOptions, read: &CastOptions) -> Result<DataFrame> {
    let types = guess_csv_types(path, options, read)?;
    typed(&crate::read_csv(path, options.clone())?, &types, read)
}

/// `frame` with its columns converted to `types`.
fn typed(frame: &DataFrame, types: &[DataType], read: &CastOptions) -> Result<DataFrame> {
    let schema = frame.schema();
    let casts = schema.fields().iter().zip(types);
    frame.cast_columns(
        casts
            .map(|(field, to)| Cast::new(field.name(), to.clone(), read))
            .collect(),
    )
}

fn export(frame: &DataFrame, target: &Path, format: &ExportFormat) -> Result<()> {
    match format {
        ExportFormat::Csv(options) => frame.write_csv(target, options.clone()),
        ExportFormat::JsonLines => frame.write_ndjson(target),
        ExportFormat::JsonArray => frame.write_json(target),
    }
}

#[test]
fn csv_reads_as_text_and_types_are_guessed_apart() {
    let dir = TempDir::new();
    let path = dir.join("people.csv");
    std::fs::write(
        &path,
        "\u{feff}id,name,score,ok,when\n01,Ana,1.5,true,2024-01-02\n2,\"Bo, Jr.\",,false,2024-02-03\n3,Cy,2,true,\n",
    )
    .unwrap();
    let options = CsvOptions::default();
    let text = crate::read_csv(&path, options.clone()).unwrap();
    assert!(types(&text).iter().all(|t| t == &DataType::Utf8));
    let c = cells(&text);
    assert_eq!(c[0][0].as_deref(), Some("01"));
    assert_eq!(c[1][1].as_deref(), Some("Bo, Jr."));
    assert_eq!((&c[1][2], &c[2][4]), (&None, &None));
    assert_eq!(cells(&text.keep_rows(0..2).unwrap()), {
        let first = preview_csv(&path, &options, 2).unwrap();
        format_batch(&first).unwrap()
    });

    let doc = import_csv(&path, &options, &CastOptions::default()).unwrap();
    assert_eq!(
        types(&doc),
        [
            DataType::Int64,
            DataType::Utf8,
            DataType::Float64,
            DataType::Boolean,
            DataType::Date32
        ]
    );
    let c = cells(&doc);
    assert_eq!(c[0][0].as_deref(), Some("1"));
    assert_eq!((&c[1][2], &c[2][4]), (&None, &None));
}

#[test]
fn csv_encodings_and_columns_without_a_header() {
    let dir = TempDir::new();
    let path = dir.join("eu.csv");
    // Latin-1 "é" and decimal commas, semicolon separated, no header.
    let mut bytes = b"1;Caf".to_vec();
    bytes.push(0xE9);
    bytes.extend_from_slice(b";1,5\n2;X;abc\n");
    std::fs::write(&path, bytes).unwrap();
    let options = CsvOptions {
        delimiter: b';',
        header: false,
        encoding: TextEncoding::Latin1,
        ..CsvOptions::default()
    };
    let read = CastOptions {
        decimal: ',',
        on_error: OnError::ErrorColumn,
        ..CastOptions::default()
    };
    // "abc" makes the third column text.
    let guessed = guess_csv_types(&path, &options, &read).unwrap();
    assert_eq!(
        guessed,
        [DataType::Int64, DataType::Utf8, DataType::Utf8],
        "one number in two"
    );
    let text = crate::read_csv(&path, options).unwrap();
    let number = Cast::new("column_3", DataType::Float64, &read);
    let doc = text.cast_columns(vec![number]).unwrap();
    let c = cells(&doc);
    assert_eq!(c[0][1].as_deref(), Some("Café"));
    assert_eq!(c[0][2].as_deref(), Some("1.5"));
    // The invalid value is kept as text in an error column.
    assert_eq!(doc.schema().field(3).name(), "column_3 errors");
    assert_eq!((&c[1][2], c[1][3].as_deref()), (&None, Some("abc")));
}

#[test]
fn csv_names_given_twice_are_numbered() {
    let dir = TempDir::new();
    let path = dir.join("twice.csv");
    std::fs::write(&path, "a,a,a_2,b,a\n1,2,3,4,5\n").unwrap();
    let frame = crate::read_csv(&path, CsvOptions::default()).unwrap();
    let schema = frame.schema();
    let names: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    assert_eq!(names, ["a", "a_3", "a_2", "b", "a_4"]);
}

#[test]
fn csv_converts_straight_to_parquet() {
    let dir = TempDir::new();
    let path = dir.join("people.csv");
    let mut text = String::from("id,name,score\n");
    for i in 0..3000 {
        text.push_str(&format!("{i},\"n\n{i}\",{}.5\n", i % 7));
    }
    std::fs::write(&path, &text).unwrap();
    let target = dir.join("direct.parquet");
    let saved = dir.join("saved.parquet");
    let read = |p: &Path| {
        let frame = crate::read_parquet(p, false).unwrap();
        (
            frame.schema(),
            frame.rows(0..frame.num_rows().unwrap()).unwrap(),
        )
    };
    // The same file as reading, casting (one column with its errors) and
    // saving.
    let options = CsvOptions::default();
    let cast = |column: &str, to, on_error| {
        let options = CastOptions {
            on_error,
            ..CastOptions::default()
        };
        Cast::new(column, to, &options)
    };
    let casts = [
        cast("score", DataType::Float64, crate::OnError::Fail),
        cast("name", DataType::Int64, crate::OnError::ErrorColumn),
    ];
    for casts in [&casts[..], &[]] {
        convert_csv(&path, &options, casts, &target).unwrap();
        let mut doc = crate::read_csv(&path, options.clone()).unwrap();
        if !casts.is_empty() {
            doc = doc.cast_columns(casts.to_vec()).unwrap();
        }
        assert_eq!(doc.num_rows().unwrap(), 3000);
        doc.write_parquet(&saved, &crate::WriterSettings::default())
            .unwrap();
        assert_eq!(read(&target), read(&saved));
    }

    // A value that doesn't fit: nothing written.
    let other = dir.join("other.parquet");
    let strict = [cast("name", DataType::Int64, crate::OnError::Fail)];
    let error = convert_csv(&path, &options, &strict, &other).unwrap_err();
    assert_eq!(error.code(), Some(crate::error::ErrorCode::CastValue));
    assert!(!other.exists());
    let files = dir.path().read_dir().unwrap().count();
    assert_eq!(files, 3, "no temporary files");
}

#[test]
fn quote_characters() {
    let dir = TempDir::new();
    let path = dir.join("q.csv");
    std::fs::write(&path, "a|b\n'x|y'|\"z\"\n").unwrap();
    let read = |quote| {
        let options = CsvOptions {
            delimiter: b'|',
            quote,
            ..CsvOptions::default()
        };
        cells(&crate::read_csv(&path, options).unwrap())
    };
    assert_eq!(
        read(Some(b'\'')),
        [[Some("x|y".to_owned()), Some("\"z\"".into())]]
    );
    // Without quoting, quotes are ordinary text.
    std::fs::write(&path, "a|b\n'x'|\"z\"\n").unwrap();
    assert_eq!(read(None), [[Some("'x'".to_owned()), Some("\"z\"".into())]]);
    std::fs::write(&path, "a|b\n'x|y'|\"z\"\n").unwrap();

    let out = dir.join("out.csv");
    let doc = crate::read_csv(
        &path,
        CsvOptions {
            delimiter: b'|',
            quote: Some(b'\''),
            ..CsvOptions::default()
        },
    )
    .unwrap();
    let export_with = |quote| {
        let options = CsvExportOptions {
            delimiter: b'|',
            quote,
            ..CsvExportOptions::default()
        };
        export(&doc, &out, &ExportFormat::Csv(options)).unwrap();
        std::fs::read_to_string(&out).unwrap()
    };
    assert_eq!(export_with(Some(b'\'')).lines().nth(1), Some("'x|y'|\"z\""));
    assert_eq!(export_with(None).lines().nth(1), Some("x|y|\"z\""));
}

#[test]
fn large_csv_is_paged_and_cancellable() {
    let dir = TempDir::new();
    let path = dir.join("big.csv");
    let mut text = String::from("n,label\n");
    for i in 0..200_000 {
        text.push_str(&format!("{i},row {i}\n"));
    }
    std::fs::write(&path, text).unwrap();
    let data = read_csv_data(&path, &CsvOptions::default(), 1024, &mut |_| true).unwrap();
    assert_eq!(data.mode(), crate::SourceMode::Paged);
    assert_eq!(data.num_rows(), 200_000);
    let last = format_batch(&data.read(199_999..200_000).unwrap()).unwrap();
    assert_eq!(last[0][1].as_deref(), Some("row 199999"));
    let result = read_csv_data(&path, &CsvOptions::default(), 1024, &mut |f| f < 0.5);
    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn json_lines_and_arrays() {
    let dir = TempDir::new();
    let lines = dir.join("a.ndjson");
    std::fs::write(
        &lines,
        "{\"a\": 1, \"b\": \"x\"}\n{\"a\": 2, \"b\": null, \"c\": {\"d\": [1, 2]}}\n",
    )
    .unwrap();
    let array = dir.join("a.json");
    std::fs::write(
        &array,
        "[\n {\"a\": 1, \"b\": \"x\"},\n {\"a\": 2, \"b\": null, \"c\": {\"d\": [1, 2]}}\n]",
    )
    .unwrap();
    let from_lines = crate::read_json(&lines).unwrap();
    let from_array = crate::read_json(&array).unwrap();
    assert_eq!(from_lines.num_rows().unwrap(), 2);
    assert_eq!(cells(&from_lines), cells(&from_array));
    assert!(matches!(
        from_lines.schema().field(2).data_type(),
        DataType::Struct(_)
    ));
    assert_eq!(preview_json(&array, 1).unwrap().num_rows(), 1);
    let tricky = dir.join("t.json");
    std::fs::write(&tricky, r#"[{"s": "a]},{\"b"}]"#).unwrap();
    let doc = crate::read_json(&tricky).unwrap();
    assert_eq!(cells(&doc)[0][0].as_deref(), Some("a]},{\"b"));
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "[1, 2]").unwrap();
    assert!(crate::read_json(&bad).is_err());
}

#[test]
fn export_round_trips() {
    let dir = TempDir::new();
    let path = dir.join("m.parquet");
    veta_testkit::fixtures::mixed_settings(&path);
    let doc = crate::read_parquet(&path, false).unwrap();
    let output = doc.clone();

    let csv = dir.join("out.csv");
    export(
        &output,
        &csv,
        &ExportFormat::Csv(CsvExportOptions::default()),
    )
    .unwrap();
    let back = import_csv(&csv, &CsvOptions::default(), &CastOptions::default()).unwrap();
    assert_eq!(cells(&back), cells(&doc));

    let eu = dir.join("eu.csv");
    let options = CsvExportOptions {
        delimiter: b';',
        decimal: ',',
        ..CsvExportOptions::default()
    };
    export(&output, &eu, &ExportFormat::Csv(options)).unwrap();
    let text = std::fs::read_to_string(&eu).unwrap();
    assert!(text.lines().nth(2).unwrap().contains(";0,5;"), "{text}");
    let back = import_csv(
        &eu,
        &CsvOptions {
            delimiter: b';',
            ..CsvOptions::default()
        },
        &CastOptions {
            decimal: ',',
            ..CastOptions::default()
        },
    )
    .unwrap();
    assert_eq!(cells(&back), cells(&doc));

    for format in [ExportFormat::JsonLines, ExportFormat::JsonArray] {
        let json = dir.join("out.json");
        export(&output, &json, &format).unwrap();
        let back = crate::read_json(&json).unwrap();
        assert_eq!(back.num_rows().unwrap(), 1000);
        assert_eq!(cells(&back)[1], cells(&doc)[1]);
    }
}

#[test]
fn more_encodings_dates_and_late_json_keys() {
    let dir = TempDir::new();
    // UTF-16 LE with a byte order mark, read with the default (UTF-8).
    let path = dir.join("u16.csv");
    let text = "name,when\nzoë,31/12/2024\n€uro,01/02/2023\n";
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&path, bytes).unwrap();
    let read = CastOptions {
        format: Some("%d/%m/%Y".into()),
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    let doc = import_csv(&path, &CsvOptions::default(), &read).unwrap();
    assert_eq!(types(&doc), [DataType::Utf8, DataType::Date32]);
    let cells = crate::display::format_batch(&doc.rows(0..2).unwrap()).unwrap();
    assert_eq!(cells[0][0].as_deref(), Some("zoë"));
    assert_eq!(cells[1][0].as_deref(), Some("€uro"));
    assert_eq!(cells[0][1].as_deref(), Some("2024-12-31"));

    // Written back with the same format (#324); a bad one is refused.
    let written = dir.join("dates.csv");
    let csv = |format: &str| CsvExportOptions {
        date_format: Some(format.into()),
        ..CsvExportOptions::default()
    };
    doc.write_csv(&written, csv("%d/%m/%Y")).unwrap();
    assert!(
        std::fs::read_to_string(&written)
            .unwrap()
            .contains("31/12/2024")
    );
    assert!(doc.write_csv(&written, csv("%Q")).is_err());

    // Windows-1252: 0x80 is €.
    let path = dir.join("w.csv");
    std::fs::write(&path, b"a\n\x80 5\n").unwrap();
    let options = CsvOptions {
        encoding: TextEncoding::Windows1252,
        ..CsvOptions::default()
    };
    let doc = crate::read_csv(&path, options).unwrap();
    let cells = crate::display::format_batch(&doc.rows(0..1).unwrap()).unwrap();
    assert_eq!(cells[0][0].as_deref(), Some("€ 5"));

    // A key that first appears after the inference window is kept.
    let path = dir.join("late.ndjson");
    let mut lines: String = (0..1500).map(|i| format!("{{\"a\": {i}}}\n")).collect();
    lines.push_str("{\"a\": 1, \"late\": \"x\"}\n");
    std::fs::write(&path, lines).unwrap();
    let doc = crate::read_json(&path).unwrap();
    assert_eq!(doc.num_columns(), 2);
    let last = crate::display::format_batch(&doc.rows(1500..1501).unwrap()).unwrap();
    assert_eq!(last[0][1].as_deref(), Some("x"));
}

#[test]
fn utf16_split_across_chunks() {
    // A surrogate pair split between two decode calls.
    let text = "a😀b";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let (first, rest) = decode_utf16(&bytes[..4], true, false);
    let mut all = rest;
    all.extend_from_slice(&bytes[4..]);
    let (second, rest) = decode_utf16(&all, true, true);
    assert!(rest.is_empty());
    let joined = String::from_utf8([first, second].concat()).unwrap();
    assert_eq!(joined, text);
}

#[test]
fn guess_follows_most_values_and_separators() {
    let dir = TempDir::new();
    let path = dir.join("es.csv");
    std::fs::write(
        &path,
        "amount;units;mixed;code\n1.234,50;3;1;A1\n99,95;1;2,5;B2\n12,00;x;3;C3\n7;4;4;4\n",
    )
    .unwrap();
    let options = CsvOptions {
        delimiter: b';',
        ..CsvOptions::default()
    };
    let read = CastOptions {
        decimal: ',',
        thousands: Some('.'),
        ..CastOptions::default()
    };
    let types = guess_csv_types(&path, &options, &read).unwrap();
    // Thousands dots read; three in four whole numbers is enough; floats
    // fit more values than whole numbers; one number in four isn't enough.
    assert_eq!(
        types,
        [
            DataType::Float64,
            DataType::Int64,
            DataType::Float64,
            DataType::Utf8,
        ]
    );
}

#[test]
fn json_dates_are_text_and_large_numbers_keep_their_digits() {
    let dir = TempDir::new();
    let path = dir.join("types.ndjson");
    std::fs::write(
        &path,
        r#"{"u": 18446744073709551615, "neg": -9223372036854775809, "sci": 6.02e23, "mixed": 18446744073709551615, "long": 1234567890123456789012345678901234567890}
{"u": 0, "neg": 18446744073709551615, "sci": 1e30, "mixed": 1.5, "long": 1}
{"day": "2021-03-14", "at": "2026-03-29T01:30:00.5", "utc": "2026-03-29T01:30:00+01:00", "part": "2026-03-29T01:30:00Z", "both": "2021-03-14"}
{"day": null, "at": "2026-03-29 01:30:00", "utc": "2026-03-29T01:30:00Z", "part": "2026-03-29T01:30:00", "both": "2026-03-29T01:30:00"}
{"bad": "2021-02-30", "code": "2021-03-14", "in": {"day": "2021-03-14", "big": [18446744073709551615, null]}}
{"bad": "2021-02-01", "code": "", "in": {"day": null, "big": []}}
"#,
    )
    .unwrap();
    let doc = crate::read_json(&path).unwrap();
    let schema = doc.schema();
    let type_of =
        |name: &str| crate::display::type_name(schema.field_with_name(name).unwrap().data_type());
    for (column, expected) in [
        ("u", "uint64"),
        ("neg", "decimal(38, 0)"),
        // Written as floats, with others, or too long: floats.
        ("sci", "float64"),
        ("mixed", "float64"),
        ("long", "float64"),
        // JSON has no dates: they are text, as in the file (#375).
        ("day", "string"),
        ("utc", "string"),
        ("in", "struct<day: string, big: list<uint64>>"),
    ] {
        assert_eq!(type_of(column), expected, "{column}");
    }
    let shown = cells(&doc);
    assert_eq!(shown[0][0].as_deref(), Some("18446744073709551615"));
    assert_eq!(shown[0][1].as_deref(), Some("-9223372036854775809"));
    let utc = schema.index_of("utc").unwrap();
    assert_eq!(shown[2][utc].as_deref(), Some("2026-03-29T01:30:00+01:00"));

    // Guessed, for the app to offer.
    let guessed = guess_json_types(&path).unwrap();
    let guess_of = |name: &str| crate::display::type_name(&guessed[schema.index_of(name).unwrap()]);
    for (column, expected) in [
        ("u", "uint64"),
        ("day", "date"),
        ("at", "timestamp[us]"),
        ("utc", "timestamp[us, UTC]"),
        // Some with an offset, some without: which time isn't known.
        ("part", "string"),
        ("both", "timestamp[us]"),
        // Not a date, or not all of them.
        ("bad", "string"),
        ("code", "string"),
        // Not looked into.
        ("in", "struct<day: string, big: list<uint64>>"),
    ] {
        assert_eq!(guess_of(column), expected, "{column}");
    }
    // Every value reads as its guessed type.
    let casts: Vec<Cast> = (schema.fields().iter().zip(&guessed))
        .filter(|(field, to)| field.data_type() != *to)
        .map(|(field, to)| Cast::new(field.name(), to.clone(), &CastOptions::default()))
        .collect();
    assert_eq!(doc.cast_failures(&casts).unwrap(), [0; 4]);
    let typed = cells(&doc.cast_columns(casts).unwrap());
    assert_eq!(typed[2][utc].as_deref(), Some("2026-03-29T00:30:00Z"));
}

#[test]
fn csv_large_whole_numbers_keep_their_digits() {
    let dir = TempDir::new();
    let path = dir.join("large.csv");
    std::fs::write(
        &path,
        "u,n,f\n18446744073709551615,-123456789012345678901234,1.5\n1,,18446744073709551615\n",
    )
    .unwrap();
    let read = CastOptions {
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    let doc = import_csv(&path, &CsvOptions::default(), &read).unwrap();
    assert_eq!(
        types(&doc),
        [
            DataType::UInt64,
            DataType::Decimal128(38, 0),
            DataType::Float64
        ]
    );
    let cells = cells(&doc);
    assert_eq!(cells[0][0].as_deref(), Some("18446744073709551615"));
    assert_eq!(cells[0][1].as_deref(), Some("-123456789012345678901234"));
}

#[test]
fn csv_times_with_an_offset_are_in_utc() {
    let dir = TempDir::new();
    let path = dir.join("times.csv");
    std::fs::write(
        &path,
        "offset,z,mixed,dates,local\n\
         2026-03-29T01:30:00+01:00,2026-03-29 01:30:00Z,2026-03-29T01:30:00+01:00,2026-03-29T01:30:00Z,2026-03-29T01:30:00\n\
         ,2026-03-29T01:30:00.5Z,2026-03-29T01:30:00,2026-03-29,2026-03-30T01:30:00\n",
    )
    .unwrap();
    let read = CastOptions {
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    let doc = import_csv(&path, &CsvOptions::default(), &read).unwrap();
    let types = types(&doc);
    let names: Vec<String> = types.iter().map(crate::display::type_name).collect();
    assert_eq!(
        names,
        [
            "timestamp[us, UTC]",
            "timestamp[us, UTC]",
            "string",
            "string",
            "timestamp[us]"
        ]
    );
    let cells = cells(&doc);
    assert_eq!(cells[0][0].as_deref(), Some("2026-03-29T00:30:00Z"));
}

#[test]
fn csv_times_keep_digits_that_first_appear_past_the_sample() {
    let dir = TempDir::new();
    let path = dir.join("late.csv");
    let whole = "2026-03-29T01:30:00\n".repeat(INFER_ROWS);
    let late = "2026-03-29T01:30:00.123456";
    std::fs::write(&path, format!("at\n{whole}{late}\n")).unwrap();
    let doc = import_csv(&path, &CsvOptions::default(), &CastOptions::default()).unwrap();
    assert_eq!(cells(&doc)[INFER_ROWS][0].as_deref(), Some(late));
}
