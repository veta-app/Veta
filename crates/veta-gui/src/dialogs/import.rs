//! Import a CSV file, or a JSON file with texts that look like dates.

use super::*;
use iced::widget::column;

/// Field separators offered for CSV files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Semicolon,
    Tab,
    Pipe,
    /// Typed by the user.
    Other,
}

impl Delimiter {
    pub const ALL: [Delimiter; 5] = [
        Self::Comma,
        Self::Semicolon,
        Self::Tab,
        Self::Pipe,
        Self::Other,
    ];

    fn byte(self) -> Option<u8> {
        Some(match self {
            Self::Comma => b',',
            Self::Semicolon => b';',
            Self::Tab => b'\t',
            Self::Pipe => b'|',
            Self::Other => return None,
        })
    }
}

/// The separator byte: a preset, or the single ASCII character typed.
pub(super) fn separator(delimiter: Delimiter, other: &str) -> Result<u8, String> {
    if let Some(b) = delimiter.byte() {
        return Ok(b);
    }
    match other.as_bytes() {
        [b] if b.is_ascii() && !b.is_ascii_alphanumeric() && *b != b'\n' => Ok(*b),
        _ => Err(tr("ST_DLG_CSV_SEPARATOR_INVALID")),
    }
}

/// Quote characters (text qualifiers) for CSV files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quote {
    Double,
    Single,
    None,
}

impl Quote {
    pub const ALL: [Quote; 3] = [Self::Double, Self::Single, Self::None];

    pub(super) fn byte(self) -> Option<u8> {
        match self {
            Self::Double => Some(b'"'),
            Self::Single => Some(b'\''),
            Self::None => None,
        }
    }
}

impl std::fmt::Display for Quote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr(match self {
            Self::Double => "ST_DLG_CSV_QUOTE_DOUBLE",
            Self::Single => "ST_DLG_CSV_QUOTE_SINGLE",
            Self::None => "ST_DLG_CSV_QUOTE_NONE",
        }))
    }
}

impl std::fmt::Display for Delimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr(match self {
            Self::Comma => "ST_DLG_CSV_DELIMITER_COMMA",
            Self::Semicolon => "ST_DLG_CSV_DELIMITER_SEMICOLON",
            Self::Tab => "ST_DLG_CSV_DELIMITER_TAB",
            Self::Pipe => "ST_DLG_CSV_DELIMITER_PIPE",
            Self::Other => "ST_DLG_CSV_DELIMITER_OTHER",
        }))
    }
}

/// Import a file: how it is written (a CSV), and the types its columns are
/// given, guessed at first.
#[derive(Debug, Clone)]
pub struct ImportDialog {
    pub path: std::path::PathBuf,
    format: ImportFormat,
    delimiter: Delimiter,
    /// The separator typed when `delimiter` is `Other`.
    other: String,
    quote: Quote,
    header: bool,
    encoding: TextEncoding,
    columns: TypesDialog,
    /// A JSON file's columns that look like dates.
    dated: Vec<String>,
    /// Why the file can't be read as chosen.
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ImportMessage {
    Delimiter(Delimiter),
    Other(String),
    Quote(Quote),
    Header(bool),
    Encoding(TextEncoding),
    Columns(TypesMessage),
    Import,
    Cancel,
}

impl ImportDialog {
    pub fn new(path: std::path::PathBuf) -> Self {
        let tab = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
        let format = ImportFormat::from_path(&path).unwrap_or(ImportFormat::Csv);
        let empty = SchemaRef::new(veta_core::arrow::datatypes::Schema::empty());
        let mut dialog = Self {
            path,
            format,
            delimiter: if tab {
                Delimiter::Tab
            } else {
                Delimiter::Comma
            },
            other: String::new(),
            quote: Quote::Double,
            header: true,
            encoding: TextEncoding::Utf8,
            columns: TypesDialog::new(RecordBatch::new_empty(empty), Vec::new(), false),
            dated: Vec::new(),
            error: None,
        };
        if format == ImportFormat::Csv && !tab {
            dialog.guess_delimiter();
        }
        dialog.refresh();
        dialog
    }

    /// Picks the separator that splits the first line into most fields.
    fn guess_delimiter(&mut self) {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return;
        };
        let mut head = vec![0u8; 4096];
        let n = std::io::Read::read(&mut file, &mut head).unwrap_or(0);
        let first = head[..n].split(|&b| b == b'\n').next().unwrap_or_default();
        if let Some(best) = Delimiter::ALL
            .into_iter()
            .filter_map(|d| Some((d, d.byte()?)))
            .max_by_key(|(_, b)| first.iter().filter(|&&c| c == *b).count())
            .filter(|(_, b)| first.contains(b))
            .map(|(d, _)| d)
        {
            self.delimiter = best;
            if best == Delimiter::Semicolon {
                self.columns
                    .choose(TypesMessage::Decimal(DecimalMark::Comma));
            }
        }
    }

    pub(crate) fn options(&self) -> CsvOptions {
        CsvOptions {
            delimiter: separator(self.delimiter, &self.other).unwrap_or(b','),
            quote: self.quote.byte(),
            header: self.header,
            encoding: self.encoding,
        }
    }

    /// How to import the file.
    pub(crate) fn source(&self) -> ImportSource {
        let casts = self.columns.casts();
        match self.format {
            ImportFormat::Csv => ImportSource::Csv {
                options: self.options(),
                casts,
            },
            ImportFormat::Json => ImportSource::Json { casts },
        }
    }

    /// Whether there is something to ask before importing the file. JSON
    /// says what its values are, but for dates.
    pub(crate) fn asks(&self) -> bool {
        self.format == ImportFormat::Csv || !self.dated.is_empty()
    }

    /// The types and how they are read, for scenarios.
    #[cfg(test)]
    pub(crate) fn columns(&self) -> &TypesDialog {
        &self.columns
    }

    /// Reads the first rows again, and guesses the columns' types.
    fn refresh(&mut self) {
        self.error = self.read().err();
    }

    fn read(&mut self) -> Result<(), String> {
        let (path, rows) = (&self.path, crate::app::SAMPLE_ROWS);
        let (sample, types) = match self.format {
            ImportFormat::Csv => {
                separator(self.delimiter, &self.other)?;
                let options = self.options();
                let types = guess_csv_types(path, &options, self.columns.options());
                (preview_csv(path, &options, rows), types)
            }
            ImportFormat::Json => (preview_json(path, rows), guess_json_types(path)),
        };
        let shown = |e| error_text(&e);
        self.columns
            .set_columns(sample.map_err(shown)?, types.map_err(shown)?);
        if self.format == ImportFormat::Json {
            self.dated = self.columns.casts().into_iter().map(|c| c.column).collect();
        }
        Ok(())
    }

    /// What a JSON file is asked about.
    fn dates_note(&self) -> String {
        const SHOWN: usize = 5;
        let mut names = self.dated.iter().take(SHOWN).cloned().collect::<Vec<_>>();
        if self.dated.len() > SHOWN {
            names.push("…".into());
        }
        tr_with(
            "ST_DLG_IMPORT_JSON_DATES",
            &[("columns", &names.join(", "))],
        )
    }

    /// Handles a message. Returns how to import the file on submit.
    pub(crate) fn update(&mut self, message: ImportMessage) -> Option<ImportSource> {
        match message {
            ImportMessage::Delimiter(d) => self.delimiter = d,
            ImportMessage::Other(text) => self.other = text,
            ImportMessage::Quote(q) => self.quote = q,
            ImportMessage::Header(on) => self.header = on,
            ImportMessage::Encoding(e) => self.encoding = e,
            ImportMessage::Columns(message) => {
                // Other columns may be numbers with another separator.
                let guess = matches!(message, TypesMessage::Decimal(_));
                self.columns.choose(message);
                if !guess {
                    return None;
                }
            }
            ImportMessage::Cancel => return None,
            ImportMessage::Import => {
                let valid = self.error.is_none() && self.columns.is_valid();
                return valid.then(|| self.source());
            }
        }
        self.refresh();
        None
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, ImportMessage> {
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // How a CSV is written, or what a JSON file is asked about.
        let options: Element<'_, ImportMessage> = match self.format {
            ImportFormat::Csv => self.csv_view(),
            ImportFormat::Json => text(self.dates_note()).into(),
        };
        let preview: Element<'_, ImportMessage> = match &self.error {
            Some(error) => text(error.clone()).style(iced::widget::text::danger).into(),
            None => self.columns.table_view(tokens).map(ImportMessage::Columns),
        };
        let body = column![
            text(tr_with("ST_DLG_IMPORT_TITLE", &[("name", &name)]))
                .size(crate::fonts::scaled(20.0)),
            options,
            text(tr("ST_DLG_IMPORT_PREVIEW")).size(crate::fonts::scaled(15.0)),
            preview,
            self.columns
                .reading_view(tokens)
                .map(ImportMessage::Columns),
        ]
        .push(
            text(tr("ST_DLG_IMPORT_ON_ERROR_NOTE"))
                .size(crate::fonts::scaled(12.0))
                .color(tokens.muted_text),
        )
        .push(buttons(
            "ST_DLG_IMPORT_IMPORT",
            ImportMessage::Cancel,
            ImportMessage::Import,
        ))
        .spacing(14);
        card(body.into(), tokens, 820.0)
    }

    /// How a CSV file is written.
    fn csv_view(&self) -> Element<'_, ImportMessage> {
        row![
            column![
                text(tr("ST_DLG_CSV_SEPARATOR")).size(crate::fonts::scaled(13.0)),
                row![
                    pick_list(
                        Delimiter::ALL,
                        Some(self.delimiter),
                        ImportMessage::Delimiter
                    )
                    .width(160),
                ]
                .extend((self.delimiter == Delimiter::Other).then(|| {
                    text_input("", &self.other)
                        .on_input(ImportMessage::Other)
                        .width(36)
                        .into()
                }))
                .spacing(4),
            ]
            .spacing(4),
            column![
                text(tr("ST_DLG_CSV_QUOTE")).size(crate::fonts::scaled(13.0)),
                pick_list(Quote::ALL, Some(self.quote), ImportMessage::Quote).width(130),
            ]
            .spacing(4),
            self.columns.decimal_view().map(ImportMessage::Columns),
            column![
                text(tr("ST_DLG_WRITER_ENCODING")).size(crate::fonts::scaled(13.0)),
                pick_list(
                    TextEncoding::ALL.map(Labeled),
                    Some(Labeled(self.encoding)),
                    |e| ImportMessage::Encoding(e.0)
                )
                .width(150),
            ]
            .spacing(4),
            column![
                text(" ").size(crate::fonts::scaled(13.0)),
                checkbox(self.header)
                    .label(tr("ST_DLG_IMPORT_HEADER"))
                    .on_toggle(ImportMessage::Header),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .align_y(Alignment::End)
        .into()
    }
}
