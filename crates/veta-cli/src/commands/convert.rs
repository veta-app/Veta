//! `convert-file`: between Parquet, CSV and JSON.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use veta_core::recipe::types_from_json;
use veta_core::transforms::cast::{Cast, CastOptions, OnError};

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FileFormat {
    Parquet,
    Csv,
    /// A JSON array of objects.
    Json,
    /// One JSON object per line.
    Ndjson,
}

impl FileFormat {
    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "parquet" | "parq" | "pq" => Self::Parquet,
            "csv" | "tsv" | "txt" => Self::Csv,
            "json" => Self::Json,
            "ndjson" | "jsonl" => Self::Ndjson,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InputEncoding {
    Utf8,
    Latin1,
    Windows1252,
    Utf16le,
    Utf16be,
}

#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct ConvertArgs {
    /// The file to convert.
    pub input: PathBuf,
    /// Where to write the result (replaced if it exists).
    pub output: PathBuf,
    /// Input format (default: from the input's extension).
    #[arg(long, value_enum)]
    pub from: Option<FileFormat>,
    /// Output format (default: from the output's extension).
    #[arg(long = "format", value_enum)]
    pub to: Option<FileFormat>,
    /// CSV field separator, e.g. ";" or "tab" (default: "," or tab for .tsv).
    #[arg(long)]
    pub delimiter: Option<String>,
    /// CSV quote character, or "none" (default: ").
    #[arg(long)]
    pub quote: Option<String>,
    /// Type of a column, e.g. --type price=float64 (repeatable). A value
    /// that doesn't fit it stops the command, with nothing written.
    #[arg(long = "type", value_name = "COLUMN=TYPE")]
    pub types: Vec<String>,
    /// JSON file with the types of columns, e.g. {"price": "float64",
    /// "added": {"type": "date", "format": "%d/%m/%Y"}}; a column can also
    /// have "decimal", "thousands" and "on_error" ("fail", "null" or
    /// "error_column").
    #[arg(long = "types", value_name = "FILE")]
    pub types_file: Option<PathBuf>,
    /// Decimal separator of the numbers in a CSV, read with a type or
    /// written (default: ".").
    #[arg(long, value_name = "CHAR")]
    pub decimal: Option<char>,
    /// Thousands separator of the numbers in a CSV read with a type
    /// (default: none).
    #[arg(long, value_name = "CHAR")]
    pub thousands: Option<char>,
    /// Format of the dates and timestamps in a CSV, read with a type or
    /// written, e.g. "%d/%m/%Y" (default: ISO 8601).
    #[arg(long, value_name = "FORMAT")]
    pub date_format: Option<String>,
    /// The CSV input has no header row / don't write one.
    #[arg(long)]
    pub no_header: bool,
    /// CSV input encoding.
    #[arg(long, value_enum, default_value = "utf8")]
    pub encoding: InputEncoding,
}

/// The types `args` give to columns, their text read as the CSV options say
/// when the input is one.
fn given_types(args: &ConvertArgs, csv: bool) -> Result<Vec<Cast>, Error> {
    let mut read = CastOptions {
        // Error columns or nulls only where asked for: the output's columns
        // don't depend on the values, and none is lost unnoticed.
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    if csv {
        read.decimal = args.decimal.unwrap_or(read.decimal);
        read.thousands = args.thousands;
        read.format = args.date_format.clone();
    }
    let mut casts = match &args.types_file {
        Some(path) => std::fs::read_to_string(path)
            .map_err(veta_core::Error::from)
            .and_then(|text| types_from_json(&text, &read))
            .map_err(|e| crate::file_error(path, e))?,
        None => Vec::new(),
    };
    for given in &args.types {
        // The last "=": a name may have one, a type doesn't.
        let (column, name) = given.rsplit_once('=').ok_or_else(|| {
            Error::Usage(format!(
                "--type takes a column and its type, e.g. price=float64, not {given:?}"
            ))
        })?;
        casts.push(Cast::new(column, super::parse_type(name)?, &read));
    }
    Ok(casts)
}

/// Converts a file between formats. A CSV's columns are text unless their
/// type is given: a guess would make the output depend on more than the
/// input and the options (#374, #376).
pub fn convert(args: ConvertArgs, out: &mut impl Write) -> Result<(), Error> {
    use veta_core::convert::{CsvExportOptions, CsvOptions, TextEncoding, convert_csv};
    let format_of = |given: Option<FileFormat>, path: &Path| {
        given
            .or_else(|| FileFormat::from_path(path))
            .ok_or_else(|| {
                Error::Usage(format!(
                    "can't tell the format of {}; use --from/--format",
                    path.display()
                ))
            })
    };
    let from = format_of(args.from, &args.input)?;
    let to = format_of(args.to, &args.output)?;
    let typed = !args.types.is_empty() || args.types_file.is_some();
    // Refused rather than left out where a CSV has no numbers or dates.
    let reads = from == FileFormat::Csv && typed;
    let writes = to == FileFormat::Csv && from != FileFormat::Csv;
    let unused = [
        ("--decimal", args.decimal.is_some() && !reads && !writes),
        ("--thousands", args.thousands.is_some() && !reads),
        (
            "--date-format",
            args.date_format.is_some() && !reads && !writes,
        ),
    ];
    if let Some((name, _)) = unused.iter().find(|(_, unused)| *unused) {
        return Err(Error::Usage(match from {
            FileFormat::Csv => format!(
                "{name} needs the types of the columns it is for (--type or --types): without them a CSV is read as text"
            ),
            _ => format!("{name} is for numbers and dates in a CSV"),
        }));
    }
    let tab = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
    let delimiter = |path: &Path| -> Result<u8, Error> {
        match args.delimiter.as_deref() {
            None if tab(path) => Ok(b'\t'),
            None => Ok(b','),
            Some("tab" | "\\t") => Ok(b'\t'),
            Some(d) if d.len() == 1 => Ok(d.as_bytes()[0]),
            Some(d) => Err(Error::Usage(format!(
                "the delimiter must be one character, not {d:?}"
            ))),
        }
    };
    let quote = match args.quote.as_deref() {
        None => Some(b'"'),
        Some("none") => None,
        Some(q) if q.len() == 1 => Some(q.as_bytes()[0]),
        Some(q) => {
            return Err(Error::Usage(format!(
                "the quote must be one character or \"none\", not {q:?}"
            )));
        }
    };
    // Named here: below, reading and writing errors can't tell the two
    // files apart.
    if args.input.is_dir() {
        let e = std::io::Error::from(std::io::ErrorKind::IsADirectory);
        return Err(Error::File(args.input.clone(), e));
    }
    std::fs::metadata(&args.input).map_err(|e| Error::File(args.input.clone(), e))?;
    let written = |e| crate::file_error(&args.output, e);
    let casts = given_types(&args, from == FileFormat::Csv)?;
    let doc = match from {
        FileFormat::Parquet => crate::open(&args.input)?,
        FileFormat::Csv => {
            let options = CsvOptions {
                delimiter: delimiter(&args.input)?,
                quote,
                header: !args.no_header,
                encoding: match args.encoding {
                    InputEncoding::Utf8 => TextEncoding::Utf8,
                    InputEncoding::Latin1 => TextEncoding::Latin1,
                    InputEncoding::Windows1252 => TextEncoding::Windows1252,
                    InputEncoding::Utf16le => TextEncoding::Utf16Le,
                    InputEncoding::Utf16be => TextEncoding::Utf16Be,
                },
            };
            // Straight into a Parquet file.
            if to == FileFormat::Parquet {
                convert_csv(&args.input, &options, &casts, &args.output).map_err(written)?;
                writeln!(out, "Saved {}", args.output.display())?;
                return Ok(());
            }
            veta_core::read_csv(&args.input, options)
                .map_err(|e| crate::file_error(&args.input, e))?
        }
        FileFormat::Json | FileFormat::Ndjson => {
            veta_core::read_json(&args.input).map_err(|e| crate::file_error(&args.input, e))?
        }
    };
    let doc = match casts.is_empty() {
        true => doc,
        false => doc.cast_columns(casts)?,
    };
    match to {
        FileFormat::Parquet => {
            doc.write_parquet(&args.output, &doc.writer_settings())
                .map_err(written)?;
            writeln!(out, "Saved {}", args.output.display())?;
            return Ok(());
        }
        FileFormat::Csv => doc
            .write_csv(
                &args.output,
                CsvExportOptions {
                    delimiter: delimiter(&args.output)?,
                    quote,
                    header: !args.no_header,
                    decimal: args.decimal.unwrap_or('.'),
                    date_format: args.date_format.clone(),
                },
            )
            .map_err(written)?,
        FileFormat::Json => doc.write_json(&args.output).map_err(written)?,
        FileFormat::Ndjson => doc.write_ndjson(&args.output).map_err(written)?,
    }
    writeln!(
        out,
        "Wrote {} rows to {}",
        doc.num_rows()?,
        args.output.display()
    )?;
    Ok(())
}
