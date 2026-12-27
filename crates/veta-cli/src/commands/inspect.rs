//! Reading files: `info`, `schema`, `head` and `stats`.

use std::io::Write;

use std::path::Path;
use veta_core::DataFrame;
use veta_core::arrow::datatypes::{DataType, Field};

use veta_core::arrow::array::{Array, AsArray};
use veta_core::display::{format_batch, type_name, values_json};
use veta_core::{Stat, StatValue};
use veta_fmt::{abbreviate, format_float, format_stat_value, human_bytes};

use crate::{Error, table};

pub(crate) fn info(path: &Path, doc: &DataFrame, out: &mut impl Write) -> Result<(), Error> {
    let writer = doc.writer_settings();
    let meta = doc.metadata();
    writeln!(out, "File:        {}", path.display())?;
    if let Some(info) = doc.file_info() {
        writeln!(
            out,
            "Size:        {} ({} uncompressed)",
            human_bytes(info.file_size),
            human_bytes(info.uncompressed_size())
        )?;
        writeln!(out, "Rows:        {}", doc.num_rows()?)?;
        writeln!(out, "Columns:     {}", doc.num_columns())?;
        writeln!(
            out,
            "Row groups:  {} (max {} rows)",
            info.row_groups.len(),
            writer.max_row_group_rows
        )?;
    }
    writeln!(out, "Format:      {}", writer.format_version)?;
    if let Some(created_by) = &meta.created_by {
        writeln!(out, "Created by:  {created_by}")?;
    }

    if !meta.key_value.is_empty() {
        writeln!(out, "\nMetadata:")?;
        for kv in &meta.key_value {
            match &kv.value {
                Some(value) => writeln!(out, "  {} = {}", kv.key, abbreviate(value, 80))?,
                None => writeln!(out, "  {}", kv.key)?,
            }
        }
    }

    writeln!(out)?;
    print_writer_settings(doc, out)
}

/// Prints per-column writer settings as a table.
pub(crate) fn print_writer_settings(doc: &DataFrame, out: &mut impl Write) -> Result<(), Error> {
    let writer = doc.writer_settings();
    writeln!(
        out,
        "Writer: format {}, {} rows per row group",
        writer.format_version, writer.max_row_group_rows
    )?;
    let leaves = veta_core::io::leaf_columns(&doc.schema())?;
    let header = [
        "column",
        "compression",
        "encoding",
        "dictionary",
        "statistics",
        "bloom",
    ];
    // One row per leaf column, as Parquet keeps the settings (#347).
    let rows = leaves
        .iter()
        .map(|leaf| {
            let c = writer.column(&leaf.path);
            vec![
                Some(leaf.name.clone()),
                Some(c.compression.to_string()),
                Some(c.encoding.to_string()),
                Some(yes_no(c.dictionary).to_owned()),
                Some(c.statistics.to_string()),
                Some(yes_no(c.bloom_filter).to_owned()),
            ]
        })
        .collect::<Vec<_>>();
    table::write(out, &header.map(String::from), None, &rows, &[false; 6])?;
    Ok(())
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub(crate) fn schema(doc: &DataFrame, out: &mut impl Write) -> Result<(), Error> {
    fn field(out: &mut impl Write, f: &Field, depth: usize) -> std::io::Result<()> {
        let indent = "  ".repeat(depth);
        let required = if f.is_nullable() { "" } else { " (required)" };
        let ty = match f.data_type() {
            DataType::Struct(_) => "struct".to_owned(),
            other => type_name(other),
        };
        writeln!(out, "{indent}{}: {ty}{required}", f.name())?;
        if let DataType::Struct(children) = f.data_type() {
            for child in children {
                field(out, child, depth + 1)?;
            }
        }
        Ok(())
    }
    for f in doc.schema().fields() {
        field(out, f, 0)?;
    }
    Ok(())
}

pub(crate) fn head(doc: &DataFrame, rows: usize, out: &mut impl Write) -> Result<(), Error> {
    let schema = doc.schema();
    let batch = doc.head(rows)?;
    let mut cells = format_batch(&batch)?;
    // Nested values as JSON, as set-cell takes them and copies give them
    // (#336): `{"city":"Oslo"}`, with text quoted and nulls plain.
    for (c, column) in batch.columns().iter().enumerate() {
        if column.data_type().is_nested() {
            for (row, json) in values_json(column.as_ref())?.into_iter().enumerate() {
                cells[row][c] = json;
            }
        }
    }
    let names: Vec<String> = schema.fields().iter().map(|f| f.name().clone()).collect();
    let types: Vec<String> = schema
        .fields()
        .iter()
        .map(|f| type_name(f.data_type()))
        .collect();
    let right: Vec<bool> = schema
        .fields()
        .iter()
        .map(|f| veta_fmt::is_numeric(f.data_type()))
        .collect();
    table::write(out, &names, Some(&types), &cells, &right)?;
    let total = doc.num_rows()?;
    if total > rows {
        writeln!(out, "({} of {total} rows)", batch.num_rows())?;
    }
    Ok(())
}

/// What `stats` shows besides the summary.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StatsOptions {
    pub json: bool,
    /// The most frequent value, if any is there twice.
    pub top: bool,
    /// Lengths of text, lists and maps.
    pub lengths: bool,
}

/// The summary's statistics, as `describe` names them, and the CLI's.
const SUMMARY: [(&str, &str); 10] = [
    ("count", "count"),
    ("null_count", "nulls"),
    ("n_unique", "distinct"),
    ("min", "min"),
    ("max", "max"),
    ("mean", "mean"),
    ("std", "std dev"),
    ("25%", "q1"),
    ("50%", "median"),
    ("75%", "q3"),
];

pub(crate) fn stats(
    doc: &DataFrame,
    columns: Vec<String>,
    options: StatsOptions,
    out: &mut impl Write,
) -> Result<(), Error> {
    let doc = match columns.is_empty() {
        true => doc.clone(),
        false => doc.keep_columns(columns)?,
    };
    let summary = doc.describe()?;
    let names = doc.columns();
    // Each statistic's row of the summary, as text per column.
    let described = summary.rows(0..summary.num_rows()?)?;
    let statistic = |name: &str| -> Result<Vec<Option<String>>, Error> {
        let row = (0..described.num_rows())
            .find(|&r| described.column(0).as_string::<i32>().value(r) == name)
            .ok_or_else(|| Error::Usage(format!("no {name} in the summary")))?;
        Ok((1..described.num_columns())
            .map(|c| {
                let column = described.column(c).as_string::<i32>();
                column.is_valid(row).then(|| column.value(row).to_owned())
            })
            .collect())
    };
    let mut headers: Vec<(String, bool)> = vec![("column".into(), false), ("type".into(), false)];
    let mut values: Vec<Vec<Option<String>>> = vec![
        names.iter().cloned().map(Some).collect(),
        doc.column_types()
            .iter()
            .map(|(_, t)| Some(type_name(t)))
            .collect(),
    ];
    let types = doc.column_types();
    for (key, header) in SUMMARY {
        let right = !matches!(key, "min" | "max");
        headers.push((header.into(), right));
        let mut row = statistic(key)?;
        if key == "std" {
            // Of dates and times, a duration (#298).
            for (value, (_, data_type)) in row.iter_mut().zip(&types) {
                if let (Some(text), Some(per)) = (value.as_ref(), seconds_per_unit(data_type))
                    && let Ok(x) = text.parse::<f64>()
                {
                    *value = Some(veta_fmt::format_duration(x * per));
                }
            }
        }
        values.push(row);
    }
    if options.lengths {
        headers.push(("length".into(), false));
        values.push(lengths(&doc)?);
    }
    if options.top {
        headers.push(("most frequent".into(), false));
        // Not where every value is different: none is more frequent (#346).
        let (counts, distinct) = (statistic("count")?, statistic("n_unique")?);
        let repeated: Vec<bool> = counts.iter().zip(&distinct).map(|(c, d)| c != d).collect();
        let modes = doc.stats(.., &[Stat::Mode])?;
        values.push(
            modes
                .iter()
                .zip(&repeated)
                .map(|(m, repeated)| match &m[0] {
                    StatValue::Value(v) if *repeated && v.is_valid(0) => {
                        Some(abbreviate(&format_stat_value(v), 30))
                    }
                    _ => None,
                })
                .collect(),
        );
    }
    let rows: Vec<Vec<Option<String>>> = (0..names.len())
        .map(|i| values.iter().map(|v| v[i].clone()).collect())
        .collect();
    if options.json {
        let numeric: Vec<bool> = doc
            .column_types()
            .iter()
            .map(|(_, t)| veta_fmt::is_numeric(t))
            .collect();
        return json(&headers, &rows, &numeric, out);
    }
    // Numbers shortened for the table.
    let rows: Vec<Vec<Option<String>>> = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(&headers)
                .map(|(value, (header, _))| match header.as_str() {
                    "mean" | "std dev" | "q1" | "median" | "q3" => value.map(|v| match v.parse() {
                        Ok(x) => format_float(x),
                        Err(_) => v,
                    }),
                    _ => value,
                })
                .collect()
        })
        .collect();
    let header: Vec<String> = headers.iter().map(|(h, _)| h.clone()).collect();
    let right: Vec<bool> = headers.iter().map(|(_, r)| *r).collect();
    table::write(out, &header, None, &rows, &right)?;
    Ok(())
}

/// Seconds in one underlying unit of a date, time or duration type (a day for
/// dates); `None` for other types.
fn seconds_per_unit(data_type: &DataType) -> Option<f64> {
    use veta_core::arrow::datatypes::TimeUnit;
    let unit = |unit: &TimeUnit| match unit {
        TimeUnit::Second => 1.0,
        TimeUnit::Millisecond => 1e-3,
        TimeUnit::Microsecond => 1e-6,
        TimeUnit::Nanosecond => 1e-9,
    };
    match data_type {
        DataType::Date32 => Some(86_400.0),
        DataType::Date64 => Some(1e-3),
        DataType::Timestamp(u, _)
        | DataType::Time32(u)
        | DataType::Time64(u)
        | DataType::Duration(u) => Some(unit(u)),
        _ => None,
    }
}

/// The lengths of each column's values (characters of text, items of lists,
/// entries of maps): lowest, highest and mean.
fn lengths(doc: &DataFrame) -> Result<Vec<Option<String>>, Error> {
    use veta_core::expr::{col, list, text};
    doc.column_types()
        .iter()
        .map(|(name, t)| {
            let length = match t {
                DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => {
                    text::len(col(name.as_str()))
                }
                DataType::List(_) | DataType::LargeList(_) | DataType::Map(..) => {
                    list::len(col(name.as_str()))
                }
                _ => return Ok(None),
            };
            let lengths = doc.keep_columns([name.as_str()])?.apply_formula(
                name,
                length,
                veta_core::Invalid::Nan,
            )?;
            let stats = lengths.stats(.., &[Stat::Min, Stat::Max, Stat::Mean])?;
            let [min, max, mean] = [&stats[0][0], &stats[0][1], &stats[0][2]];
            Ok(match (min, max, mean.as_number()) {
                (StatValue::Value(min), StatValue::Value(max), Some(mean)) if min.is_valid(0) => {
                    Some(format!(
                        "{}–{} (mean {})",
                        format_stat_value(min),
                        format_stat_value(max),
                        format_float(mean)
                    ))
                }
                _ => None,
            })
        })
        .collect()
}

/// The statistics as a JSON array, one object per column; numbers as
/// numbers (for min and max, of numeric columns).
fn json(
    headers: &[(String, bool)],
    rows: &[Vec<Option<String>>],
    numeric: &[bool],
    out: &mut impl Write,
) -> Result<(), Error> {
    let key = |h: &str| h.replace(' ', "_");
    writeln!(out, "[")?;
    for (i, row) in rows.iter().enumerate() {
        writeln!(out, "  {{")?;
        for (j, ((header, right), value)) in headers.iter().zip(row).enumerate() {
            let is_number = *right || (numeric[i] && matches!(header.as_str(), "min" | "max"));
            let text = match value {
                None => "null".to_owned(),
                Some(v) if is_number && v.parse::<f64>().is_ok_and(f64::is_finite) => v.clone(),
                Some(v) => json_string(v),
            };
            let comma = if j + 1 < row.len() { "," } else { "" };
            writeln!(out, "    {}: {text}{comma}", json_string(&key(header)))?;
        }
        let comma = if i + 1 < rows.len() { "," } else { "" };
        writeln!(out, "  }}{comma}")?;
    }
    writeln!(out, "]")?;
    Ok(())
}

/// `text` as a JSON string.
fn json_string(text: &str) -> String {
    let mut s = String::with_capacity(text.len() + 2);
    s.push('"');
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}
