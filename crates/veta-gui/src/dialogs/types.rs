//! The types given to a table's columns: the dialog of the step that
//! converts several, and the part of the Import dialog that chooses them.

use super::*;
use iced::widget::column;

/// Types offered for each column.
const TYPES: [CastTarget; 10] = [
    CastTarget::Text,
    CastTarget::Int64,
    CastTarget::Int32,
    CastTarget::Float64,
    CastTarget::Float32,
    CastTarget::Boolean,
    CastTarget::Date,
    CastTarget::Timestamp,
    CastTarget::TimestampUtc,
    CastTarget::Time,
];

/// Rows shown in the preview.
const PREVIEW_ROWS: usize = 12;
/// Width of a column in the preview.
const COLUMN_WIDTH: f32 = 180.0;

/// Decimal separators, for the pick lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalMark {
    Dot,
    Comma,
}

impl DecimalMark {
    pub const ALL: [DecimalMark; 2] = [Self::Dot, Self::Comma];

    pub(super) fn char(self) -> char {
        match self {
            Self::Dot => '.',
            Self::Comma => ',',
        }
    }
}

impl std::fmt::Display for DecimalMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr(match self {
            Self::Dot => "ST_DLG_CAST_SEPARATOR_DOT",
            Self::Comma => "ST_DLG_CAST_SEPARATOR_COMMA",
        }))
    }
}

/// The first rows of a table, with the type chosen for each column.
#[derive(Debug, Clone)]
pub struct TypesDialog {
    /// The first rows, before converting.
    sample: RecordBatch,
    /// By column; `None` for one that keeps its type.
    casts: Vec<Option<Cast>>,
    /// How columns given a type here are read.
    options: CastOptions,
    /// The date format as typed.
    date_format: String,
    /// The sample converted, and how many values of each column weren't.
    preview: Result<(RecordBatch, Vec<u64>), String>,
}

#[derive(Debug, Clone)]
pub enum TypesMessage {
    Type(usize, CastTarget),
    Decimal(DecimalMark),
    DateFormat(String),
    OnError(OnError),
    Apply,
    Cancel,
}

impl TypesDialog {
    /// For a step with `casts` on a table that starts with `sample`;
    /// `stopped` if it did, on a value that doesn't fit.
    pub fn new(sample: RecordBatch, casts: Vec<Cast>, stopped: bool) -> Self {
        // What the step's columns are read with is offered for others.
        let number = casts.iter().find(|c| c.to.is_numeric());
        let format = casts.iter().find_map(|c| c.options.format.clone());
        // Casts whose values all fit say to stop, which isn't a choice made
        // for the next one (decision 102).
        let chosen = casts
            .iter()
            .map(|c| c.options.on_error)
            .find(|e| *e != OnError::Fail);
        let options = CastOptions {
            format: format.clone(),
            on_error: chosen.unwrap_or(match stopped {
                true => OnError::Fail,
                false => OnError::ErrorColumn,
            }),
            ..number.map(|c| c.options.clone()).unwrap_or_default()
        };
        let schema = sample.schema();
        let cast_of = |name: &String| casts.iter().find(|c| &c.column == name).cloned();
        let mut dialog = Self {
            casts: schema.fields().iter().map(|f| cast_of(f.name())).collect(),
            sample,
            options,
            date_format: format.unwrap_or_default(),
            preview: Err(String::new()),
        };
        dialog.refresh();
        dialog
    }

    /// Changes the table to one that starts with `sample`, its columns
    /// given `types`.
    pub(super) fn set_columns(&mut self, sample: RecordBatch, types: Vec<DataType>) {
        self.sample = sample;
        self.casts = types
            .into_iter()
            .enumerate()
            .map(|(i, to)| self.cast_to(i, to))
            .collect();
        self.refresh();
    }

    /// How columns given a type here are read.
    pub(crate) fn options(&self) -> &CastOptions {
        &self.options
    }

    pub(super) fn is_valid(&self) -> bool {
        self.preview.is_ok()
    }

    /// The casts that give the columns their types.
    pub(super) fn casts(&self) -> Vec<Cast> {
        self.casts.iter().flatten().cloned().collect()
    }

    /// The cast of column `i` to type `to`; `None` if it has it already.
    fn cast_to(&self, i: usize, to: DataType) -> Option<Cast> {
        let schema = self.sample.schema();
        let field = schema.fields().get(i)?;
        (field.data_type() != &to).then(|| Cast::new(field.name(), to, &self.options))
    }

    fn refresh(&mut self) {
        self.preview = self.convert().map_err(|e| error_text(&e));
    }

    fn convert(&self) -> veta_core::Result<(RecordBatch, Vec<u64>)> {
        let (rows, failures) = preview_casts(&self.casts(), &self.sample)?;
        let mut failures = failures.into_iter();
        let by_column = self
            .casts
            .iter()
            .map(|cast| cast.as_ref().and_then(|_| failures.next()).unwrap_or(0))
            .collect();
        let shown = rows.num_rows().min(PREVIEW_ROWS);
        Ok((rows.slice(0, shown), by_column))
    }

    /// Handles a choice.
    pub(super) fn choose(&mut self, message: TypesMessage) {
        let casts = self.casts.iter_mut().flatten();
        match message {
            TypesMessage::Type(i, target) => {
                let cast = target.data_type().and_then(|to| self.cast_to(i, to));
                if let Some(column) = self.casts.get_mut(i) {
                    *column = cast;
                }
            }
            TypesMessage::Decimal(mark) => {
                self.options.decimal = mark.char();
                // As usual with a decimal comma (#302).
                self.options.thousands = (mark == DecimalMark::Comma).then_some('.');
                for cast in casts {
                    cast.options.decimal = self.options.decimal;
                    cast.options.thousands = self.options.thousands;
                }
            }
            TypesMessage::DateFormat(format) => {
                self.options.format =
                    Some(format.trim().to_owned()).filter(|format| !format.is_empty());
                self.date_format = format;
                for cast in casts.filter(|c| is_dated(&c.to)) {
                    cast.options.format = self.options.format.clone();
                }
            }
            TypesMessage::OnError(on_error) => {
                self.options.on_error = on_error;
                casts.for_each(|cast| cast.options.on_error = on_error);
            }
            TypesMessage::Apply | TypesMessage::Cancel => return,
        }
        self.refresh();
    }

    /// The types and how they are read, for scenarios.
    #[cfg(test)]
    pub(crate) fn choices(&self) -> String {
        let schema = self.sample.schema();
        let types: Vec<String> = schema
            .fields()
            .iter()
            .zip(&self.casts)
            .map(|(f, cast)| type_name(cast.as_ref().map_or(f.data_type(), |c| &c.to)))
            .collect();
        format!(
            "decimal {:?}, dates {}, types {}",
            self.options.decimal,
            self.options.format.as_deref().unwrap_or("ISO"),
            types.join(", ")
        )
    }

    /// The control for the decimal separator, under its label.
    pub(super) fn decimal_view(&self) -> Element<'_, TypesMessage> {
        let mark = DecimalMark::ALL
            .into_iter()
            .find(|m| m.char() == self.options.decimal);
        column![
            text(tr("ST_DLG_CSV_DECIMAL")).size(crate::fonts::scaled(13.0)),
            pick_list(DecimalMark::ALL, mark, TypesMessage::Decimal).width(140),
        ]
        .spacing(4)
        .into()
    }

    /// The first rows as they would be converted, with a type list over
    /// each column.
    pub(super) fn table_view(&self, tokens: Tokens) -> Element<'_, TypesMessage> {
        let schema = self.sample.schema();
        let (shown, failures) = match &self.preview {
            Ok((rows, failures)) => (Ok(rows), &failures[..]),
            Err(error) => (Err(error), &[][..]),
        };
        let mut header = row![].spacing(6);
        for (i, (field, cast)) in schema.fields().iter().zip(&self.casts).enumerate() {
            let data_type = cast.as_ref().map_or(field.data_type(), |c| &c.to);
            let choice = TYPES
                .into_iter()
                .find(|t| t.data_type().as_ref() == Some(data_type));
            let types: Element<'_, TypesMessage> = match field.data_type().is_nested() {
                // None of the types offered is for them.
                true => container(one_line(
                    text(type_name(data_type))
                        .size(crate::fonts::scaled(12.0))
                        .color(tokens.muted_text),
                ))
                .padding([6, 0])
                .into(),
                false => pick_list(TYPES, choice, move |t| TypesMessage::Type(i, t))
                    .placeholder(type_name(data_type))
                    .text_size(12)
                    .width(COLUMN_WIDTH)
                    .into(),
            };
            let note = match failures.get(i) {
                Some(&n) if n > 0 => tr_count("ST_DLG_IMPORT_DONT_FIT", n as i64, &[]),
                _ => " ".into(),
            };
            header = header.push(
                column![
                    text(field.name().clone())
                        .size(crate::fonts::scaled(13.0))
                        .width(COLUMN_WIDTH),
                    types,
                    text(note)
                        .size(crate::fonts::scaled(11.0))
                        .style(iced::widget::text::danger),
                ]
                .spacing(2),
            );
        }
        let mut table = column![header].spacing(3);
        match shown {
            Err(error) => table = table.push(text(error.clone()).style(iced::widget::text::danger)),
            Ok(rows) => {
                for line in veta_core::display::format_batch(rows).unwrap_or_default() {
                    let cells = line.into_iter().map(|value| {
                        let (value, color) = match value {
                            Some(v) => (v, tokens.text),
                            None => ("null".into(), tokens.muted_text),
                        };
                        let value = text(value).size(crate::fonts::scaled(12.0)).color(color);
                        one_line(value)
                    });
                    table = table.push(row(cells).spacing(6));
                }
            }
        }
        scrollable(table)
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .height(Length::Fixed(300.0))
            .into()
    }

    /// The format of dates, if a column has them, and what to do with the
    /// values that don't fit.
    pub(super) fn reading_view(&self, tokens: Tokens) -> Element<'_, TypesMessage> {
        let has_dates = self.casts.iter().flatten().any(|c| is_dated(&c.to));
        let date_format = has_dates.then(|| {
            column![
                row![
                    text(tr("ST_DLG_IMPORT_DATE_FORMAT")),
                    text_input(&tr("ST_DLG_CAST_FORMAT_AUTOMATIC"), &self.date_format)
                        .on_input(TypesMessage::DateFormat)
                        .width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                text(tr("ST_HELP_FORMAT_CODES"))
                    .size(crate::fonts::scaled(12.0))
                    .color(tokens.muted_text),
            ]
            .spacing(4)
            .into()
        });
        let on_error = row![
            text(tr("ST_DLG_IMPORT_ON_ERROR")),
            pick_list(
                OnError::ALL.map(Labeled),
                Some(Labeled(self.options.on_error)),
                |e| TypesMessage::OnError(e.0)
            )
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        column![]
            .extend(date_format)
            .push(on_error)
            .spacing(14)
            .into()
    }
}

/// `value` cut where its column of the preview ends.
fn one_line<'a>(value: iced::widget::Text<'a>) -> Element<'a, TypesMessage> {
    container(value.wrapping(iced::widget::text::Wrapping::None))
        .width(COLUMN_WIDTH)
        .clip(true)
        .into()
}

/// Whether values of type `to` are read with a date format.
fn is_dated(to: &DataType) -> bool {
    matches!(to, DataType::Date32 | DataType::Timestamp(..))
}

impl StepDialog for TypesDialog {
    fn update(&mut self, message: StepMessage) -> Option<Vec<Op>> {
        match message {
            // No step when no column is converted.
            StepMessage::Types(TypesMessage::Apply) => self.is_valid().then(|| {
                let casts = self.casts();
                let step = (!casts.is_empty()).then_some(Op::CastColumns { casts });
                step.into_iter().collect()
            }),
            StepMessage::Types(message) => {
                self.choose(message);
                None
            }
            _ => None,
        }
    }

    fn cancels(&self, message: &StepMessage) -> bool {
        matches!(message, StepMessage::Types(TypesMessage::Cancel))
    }

    fn view(&self, tokens: Tokens) -> Element<'_, StepMessage> {
        let body = column![
            text(tr("ST_DLG_TYPES_TITLE")).size(crate::fonts::scaled(20.0)),
            self.decimal_view(),
            self.table_view(tokens),
            self.reading_view(tokens),
            buttons("ST_COMMON_OK", TypesMessage::Cancel, TypesMessage::Apply),
        ]
        .spacing(14);
        card(body.into(), tokens, 820.0).map(StepMessage::Types)
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veta_core::arrow::array::StringArray;

    fn dialog(casts: Vec<Cast>) -> TypesDialog {
        let texts = |values: [&str; 3]| -> ArrayRef {
            std::sync::Arc::new(StringArray::from(values.to_vec()))
        };
        let sample = RecordBatch::try_from_iter([
            ("n", texts(["1", "2", "x"])),
            ("d", texts(["01/02/2026", "02/02/2026", "03/02/2026"])),
        ]);
        TypesDialog::new(sample.unwrap(), casts, false)
    }

    #[test]
    fn choices_change_the_casts_they_are_about() {
        let fails = CastOptions {
            on_error: OnError::Fail,
            ..CastOptions::default()
        };
        let mut dialog = dialog(vec![Cast::new("n", DataType::Int64, &fails)]);
        assert_eq!(dialog.options.on_error, OnError::ErrorColumn);
        // Failures are counted whatever is done with them.
        assert_eq!(dialog.preview.as_ref().unwrap().1, [1, 0]);

        // ISO dates don't read these; with their format they all fit.
        dialog.choose(TypesMessage::Type(1, CastTarget::Date));
        assert_eq!(dialog.preview.as_ref().unwrap().1, [1, 3]);
        dialog.choose(TypesMessage::DateFormat("%d/%m/%Y".into()));
        assert_eq!(dialog.preview.as_ref().unwrap().1, [1, 0]);
        dialog.choose(TypesMessage::OnError(OnError::Null));
        let casts = dialog.casts();
        assert_eq!(casts[0].options.format, None);
        assert_eq!(casts[1].options.format.as_deref(), Some("%d/%m/%Y"));
        assert!(casts.iter().all(|c| c.options.on_error == OnError::Null));

        // A format that can't be read is said, and not accepted.
        dialog.choose(TypesMessage::DateFormat("%Q".into()));
        assert!(!dialog.is_valid());
        let apply = StepMessage::Types(TypesMessage::Apply);
        assert_eq!(StepDialog::update(&mut dialog, apply.clone()), None);

        // Text again: nothing left to convert, so no step.
        dialog.choose(TypesMessage::Type(0, CastTarget::Text));
        dialog.choose(TypesMessage::Type(1, CastTarget::Text));
        assert_eq!(StepDialog::update(&mut dialog, apply), Some(vec![]));
    }
}
