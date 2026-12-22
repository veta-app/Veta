//! Export to CSV or JSON.

use super::*;
use iced::widget::column;

/// Formats offered for exporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportChoice {
    Csv,
    JsonLines,
    JsonArray,
}

impl std::fmt::Display for ExportChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr(match self {
            Self::Csv => "ST_DLG_EXPORT_CSV",
            Self::JsonLines => "ST_DLG_EXPORT_JSON_LINES",
            Self::JsonArray => "ST_DLG_EXPORT_JSON_ARRAY",
        }))
    }
}

/// Export the document (after all steps) to CSV or JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportDialog {
    pub choice: ExportChoice,
    delimiter: Delimiter,
    other: String,
    quote: Quote,
    error: Option<String>,
    decimal: DecimalMark,
    header: bool,
    /// Format of date and timestamp columns; empty writes ISO 8601.
    date_format: String,
    /// Struct, list and map columns: CSV gets them as JSON text (#348).
    nested: Vec<String>,
    /// The user agreed to that.
    nested_as_json: bool,
}

#[derive(Debug, Clone)]
pub enum ExportMessage {
    Format(ExportChoice),
    Delimiter(Delimiter),
    Other(String),
    Quote(Quote),
    Decimal(DecimalMark),
    Header(bool),
    DateFormat(String),
    NestedAsJson(bool),
    Export,
    Cancel,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            choice: ExportChoice::Csv,
            delimiter: Delimiter::Comma,
            other: String::new(),
            quote: Quote::Double,
            error: None,
            decimal: DecimalMark::Dot,
            header: true,
            date_format: String::new(),
            nested: Vec::new(),
            nested_as_json: false,
        }
    }
}

impl ExportDialog {
    /// For data whose columns `nested` are structs, lists or maps.
    pub fn new(nested: Vec<String>) -> Self {
        Self {
            nested,
            ..Self::default()
        }
    }

    /// CSV with nested columns, which it writes as JSON text.
    fn csv_with_nested(&self) -> bool {
        self.choice == ExportChoice::Csv && !self.nested.is_empty()
    }

    pub fn format(&self) -> ExportFormat {
        match self.choice {
            ExportChoice::Csv => ExportFormat::Csv(CsvExportOptions {
                delimiter: separator(self.delimiter, &self.other).unwrap_or(b','),
                quote: self.quote.byte(),
                header: self.header,
                decimal: self.decimal.char(),
                date_format: Some(self.date_format.trim().to_owned()).filter(|f| !f.is_empty()),
            }),
            ExportChoice::JsonLines => ExportFormat::JsonLines,
            ExportChoice::JsonArray => ExportFormat::JsonArray,
        }
    }

    /// Handles a message. Returns the format on submit.
    pub fn update(&mut self, message: ExportMessage) -> Option<ExportFormat> {
        self.error = None;
        match message {
            ExportMessage::Format(c) => self.choice = c,
            ExportMessage::Other(text) => self.other = text,
            ExportMessage::Quote(q) => self.quote = q,
            ExportMessage::Delimiter(d) => {
                self.delimiter = d;
                if d == Delimiter::Semicolon {
                    self.decimal = DecimalMark::Comma;
                }
            }
            ExportMessage::Decimal(d) => self.decimal = d,
            ExportMessage::Header(on) => self.header = on,
            ExportMessage::DateFormat(format) => self.date_format = format,
            ExportMessage::NestedAsJson(on) => self.nested_as_json = on,
            ExportMessage::Cancel => {}
            ExportMessage::Export => {
                if self.csv_with_nested() && !self.nested_as_json {
                    self.error = Some(tr("ST_DLG_EXPORT_NESTED_CONFIRM_FIRST"));
                    return None;
                }
                if self.choice == ExportChoice::Csv
                    && let Err(e) = separator(self.delimiter, &self.other)
                {
                    self.error = Some(e);
                    return None;
                }
                let format = self.date_format.trim();
                if self.choice == ExportChoice::Csv
                    && !format.is_empty()
                    && let Err(e) = veta_core::display::DateFormats::sample_date(format)
                {
                    self.error = Some(crate::i18n::errors::error_text(&e));
                    return None;
                }
                return Some(self.format());
            }
        }
        None
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, ExportMessage> {
        let labelled = |label: &str, control: Element<'static, ExportMessage>| {
            row![text(tr(label)).width(110), control]
                .spacing(12)
                .align_y(Alignment::Center)
        };
        let mut body = column![
            text(tr("ST_DLG_EXPORT_TITLE")).size(crate::fonts::scaled(20.0)),
            labelled(
                "ST_DLG_EXPORT_FORMAT",
                pick_list(
                    [
                        ExportChoice::Csv,
                        ExportChoice::JsonLines,
                        ExportChoice::JsonArray
                    ],
                    Some(self.choice),
                    ExportMessage::Format
                )
                .width(Length::Fill)
                .into()
            ),
        ]
        .spacing(14);
        if self.csv_with_nested() {
            let columns = self.nested.join(", ");
            body = body
                .push(
                    text(tr_with(
                        "ST_DLG_EXPORT_NESTED_WARNING",
                        &[("columns", &columns)],
                    ))
                    .color(tokens.danger),
                )
                .push(
                    checkbox(self.nested_as_json)
                        .label(tr("ST_DLG_EXPORT_NESTED_CONFIRM"))
                        .on_toggle(ExportMessage::NestedAsJson),
                );
        }
        if self.choice == ExportChoice::Csv {
            body = body
                .push(labelled(
                    "ST_DLG_CSV_SEPARATOR",
                    row![
                        pick_list(
                            Delimiter::ALL,
                            Some(self.delimiter),
                            ExportMessage::Delimiter,
                        )
                        .width(Length::Fill)
                    ]
                    .extend((self.delimiter == Delimiter::Other).then(|| {
                        text_input("", &self.other)
                            .on_input(ExportMessage::Other)
                            .width(36)
                            .into()
                    }))
                    .spacing(4)
                    .into(),
                ))
                .push(labelled(
                    "ST_DLG_CSV_QUOTE",
                    pick_list(Quote::ALL, Some(self.quote), ExportMessage::Quote)
                        .width(Length::Fill)
                        .into(),
                ))
                .push(labelled(
                    "ST_DLG_CSV_DECIMAL",
                    pick_list(
                        [DecimalMark::Dot, DecimalMark::Comma],
                        Some(self.decimal),
                        ExportMessage::Decimal,
                    )
                    .width(Length::Fill)
                    .into(),
                ))
                .push(labelled(
                    "ST_DLG_IMPORT_DATE_FORMAT",
                    text_input(&tr("ST_DLG_CAST_FORMAT_AUTOMATIC"), &self.date_format)
                        .on_input(ExportMessage::DateFormat)
                        .width(Length::Fill)
                        .into(),
                ))
                .push(
                    text(tr("ST_HELP_FORMAT_CODES"))
                        .size(crate::fonts::scaled(12.0))
                        .color(tokens.muted_text),
                )
                .push(
                    checkbox(self.header)
                        .label(tr("ST_DLG_EXPORT_HEADER"))
                        .on_toggle(ExportMessage::Header),
                );
        }
        if let Some(error) = &self.error {
            body = body.push(text(error.clone()).color(tokens.danger));
        }
        body = body
            .push(text(tr("ST_DLG_EXPORT_NOTE")).color(tokens.muted_text))
            .push(buttons(
                "ST_DLG_EXPORT_EXPORT",
                ExportMessage::Cancel,
                ExportMessage::Export,
            ));
        card(body.into(), tokens, 460.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_with_nested_columns_asks_first() {
        let mut dialog = ExportDialog::new(vec!["address".into()]);
        assert!(dialog.update(ExportMessage::Export).is_none());
        assert!(dialog.error.is_some());
        // As JSON, nothing to ask.
        dialog.update(ExportMessage::Format(ExportChoice::JsonLines));
        assert!(dialog.update(ExportMessage::Export).is_some());
        dialog.update(ExportMessage::Format(ExportChoice::Csv));
        dialog.update(ExportMessage::NestedAsJson(true));
        assert!(dialog.update(ExportMessage::Export).is_some());
        // Without nested columns, CSV exports straight away.
        let mut plain = ExportDialog::new(Vec::new());
        assert!(plain.update(ExportMessage::Export).is_some());
    }
}
