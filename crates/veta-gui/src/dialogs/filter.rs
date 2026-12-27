//! Keep rows that match conditions.

use super::*;
use crate::app::Banner;
use iced::widget::column;

/// Id of the value field focused when the dialog opens (the first
/// condition's, or the one added for the selected column).
pub const FILTER_VALUE_ID: iced::widget::Id = iced::widget::Id::new("filter-value");

/// Operators that apply to nested (struct, list, map) columns: equality
/// with a JSON value, text tests on their JSON text, and null tests.
const NESTED_OPS: [FilterOp; 8] = [
    FilterOp::Equals,
    FilterOp::NotEquals,
    FilterOp::Contains,
    FilterOp::NotContains,
    FilterOp::StartsWith,
    FilterOp::EndsWith,
    FilterOp::IsNull,
    FilterOp::IsNotNull,
];

/// Operators that apply to true/false columns.
const BOOL_OPS: [FilterOp; 4] = [
    FilterOp::Equals,
    FilterOp::NotEquals,
    FilterOp::IsNull,
    FilterOp::IsNotNull,
];

/// The values of a true/false column, as the table shows them.
const BOOLS: [&str; 2] = ["true", "false"];

/// Keep rows that match conditions (Power Query's "Filter Rows").
#[derive(Debug, Clone, PartialEq)]
pub struct FilterDialog {
    /// The columns, to write the formula with.
    schema: SchemaRef,
    columns: Vec<String>,
    /// Columns with nested types.
    nested: Vec<String>,
    conditions: Vec<Condition>,
    matching: Matching,
    /// Kept from an edited step: remove the matching rows.
    exclude: bool,
    error: Option<String>,
    /// The condition whose value is focused when the dialog opens.
    focused: usize,
}

/// Whether every condition or any of them must hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matching {
    All,
    Any,
}

impl std::fmt::Display for Matching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr(match self {
            Self::All => "ST_DLG_FILTER_ALL",
            Self::Any => "ST_DLG_FILTER_ANY",
        }))
    }
}

#[derive(Debug, Clone)]
pub enum FilterMessage {
    Column(usize, String),
    Op(usize, FilterOp),
    Value(usize, String),
    CaseSensitive(usize, bool),
    Add,
    Remove(usize),
    Matching(Matching),
    Apply,
    Cancel,
}

impl FilterDialog {
    /// A dialog with one condition on `column` (or the first column).
    pub fn new(schema: SchemaRef, column: Option<String>) -> Self {
        let columns: Vec<String> = schema.fields().iter().map(|f| f.name().clone()).collect();
        let column = column
            .or_else(|| columns.first().cloned())
            .unwrap_or_default();
        Self {
            conditions: vec![new_condition(&schema, column)],
            schema,
            columns,
            nested: Vec::new(),
            matching: Matching::All,
            exclude: false,
            error: None,
            focused: 0,
        }
    }

    /// A dialog editing an existing filter.
    pub fn edit(schema: SchemaRef, filter: &Filter) -> Self {
        let columns: Vec<String> = schema.fields().iter().map(|f| f.name().clone()).collect();
        Self {
            schema,
            columns,
            nested: Vec::new(),
            conditions: filter.conditions.clone(),
            matching: if filter.match_all {
                Matching::All
            } else {
                Matching::Any
            },
            exclude: filter.exclude,
            error: None,
            focused: 0,
        }
    }

    /// Adds a condition on `column` if none is on it, focused, as
    /// spreadsheets add a filter per column (#304). A filter of one
    /// condition then matches both.
    pub fn with_condition_on(mut self, column: Option<String>) -> Self {
        let Some(column) = column else { return self };
        if self.conditions.iter().any(|c| c.column == column) {
            return self;
        }
        if self.conditions.len() == 1 {
            self.matching = Matching::All;
        }
        self.conditions.push(new_condition(&self.schema, column));
        self.focused = self.conditions.len() - 1;
        self
    }

    /// Marks the columns with nested types (they offer fewer operators).
    pub fn with_nested(mut self, nested: Vec<String>) -> Self {
        self.nested = nested;
        self
    }

    fn is_nested(&self, column: &str) -> bool {
        self.nested.iter().any(|n| n == column)
    }

    /// Whether `column` holds true/false: its value is picked.
    fn is_bool(&self, column: &str) -> bool {
        column_is(&self.schema, column, |t| *t == DataType::Boolean)
    }

    pub fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    /// The filter as a step.
    pub fn step(&self, filter: &Filter) -> Op {
        Op::Filter {
            condition: filter.formula(&self.schema),
        }
    }

    /// Handles a message. Returns the filter to apply on submit.
    pub fn update(&mut self, message: FilterMessage) -> Option<Filter> {
        self.error = None;
        match message {
            FilterMessage::Column(i, column) => {
                let (nested, bool) = (self.is_nested(&column), self.is_bool(&column));
                let was_bool = self
                    .conditions
                    .get(i)
                    .is_some_and(|c| self.is_bool(&c.column));
                let new = new_condition(&self.schema, column);
                self.edit_condition(i, |c| {
                    c.column = new.column;
                    if nested && !NESTED_OPS.contains(&c.op) || bool && !BOOL_OPS.contains(&c.op) {
                        c.op = new.op;
                    }
                    if bool != was_bool {
                        c.value = new.value;
                    }
                });
            }
            FilterMessage::Op(i, op) => self.edit_condition(i, |c| c.op = op),
            FilterMessage::Value(i, value) => self.edit_condition(i, |c| c.value = value),
            FilterMessage::CaseSensitive(i, on) => {
                self.edit_condition(i, |c| c.case_sensitive = on)
            }
            FilterMessage::Add => {
                let column = self.conditions.last().map(|c| c.column.clone());
                let first = Self::new(self.schema.clone(), column).conditions;
                self.conditions.extend(first);
            }
            FilterMessage::Remove(i) => {
                if self.conditions.len() > 1 && i < self.conditions.len() {
                    self.conditions.remove(i);
                }
            }
            FilterMessage::Matching(matching) => self.matching = matching,
            FilterMessage::Cancel => {}
            FilterMessage::Apply => {
                if let Err(error) = self.check_values() {
                    self.error = Some(error);
                    return None;
                }
                return Some(Filter {
                    conditions: self.conditions.clone(),
                    match_all: self.matching == Matching::All,
                    exclude: self.exclude,
                });
            }
        }
        None
    }

    /// Values compared with columns that aren't text must be values of
    /// their type: JSON for nested columns, a date as dates are written,
    /// and so on (other text would match no row, #334).
    fn check_values(&self) -> Result<(), String> {
        for c in &self.conditions {
            let compared = c.op.needs_value()
                && !matches!(
                    c.op,
                    FilterOp::Contains
                        | FilterOp::NotContains
                        | FilterOp::StartsWith
                        | FilterOp::EndsWith
                );
            let Ok(field) = self.schema.field_with_name(&c.column) else {
                continue;
            };
            if compared && !is_text(field.data_type()) {
                veta_core::values::parse_value(Some(c.value.trim()), field.data_type()).map_err(
                    |e| match self.is_nested(&c.column) {
                        // The error shows a JSON example already.
                        true => error_text(&e),
                        false => {
                            let example = veta_core::values::json_example(field.data_type());
                            tr_with(
                                "ST_DLG_FILTER_VALUE_EXAMPLE",
                                &[
                                    ("error", &error_text(&e)),
                                    ("example", &example.trim_matches('"')),
                                ],
                            )
                        }
                    },
                )?;
            }
        }
        Ok(())
    }

    fn edit_condition(&mut self, i: usize, change: impl FnOnce(&mut Condition)) {
        if let Some(condition) = self.conditions.get_mut(i) {
            change(condition);
        }
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, FilterMessage> {
        let mut list = column![].spacing(8);
        let is_text = |c: &Condition| column_is(&self.schema, &c.column, is_text);
        let any_text = self.conditions.iter().any(is_text);
        for (i, c) in self.conditions.iter().enumerate() {
            let nested = self.is_nested(&c.column);
            let bool = self.is_bool(&c.column);
            let placeholder = tr(match nested {
                true => "ST_DLG_FILTER_JSON_VALUE",
                false => "ST_DLG_FILTER_VALUE",
            });
            let mut value = text_input(&placeholder, &c.value).width(Length::Fill);
            if i == self.focused {
                value = value.id(FILTER_VALUE_ID);
            }
            let ops: Vec<Labeled<FilterOp>> = match (nested, bool) {
                (true, _) => NESTED_OPS.map(Labeled).to_vec(),
                (_, true) => BOOL_OPS.map(Labeled).to_vec(),
                _ => FilterOp::ALL.map(Labeled).to_vec(),
            };
            if c.op.needs_value() {
                value = value
                    .on_input(move |v| FilterMessage::Value(i, v))
                    .on_submit(FilterMessage::Apply);
            }
            let picked = BOOLS.into_iter().find(|b| *b == c.value);
            let value: Element<'_, FilterMessage> = match bool && c.op.needs_value() {
                true => pick_list(BOOLS, picked, move |v| {
                    FilterMessage::Value(i, v.to_owned())
                })
                .width(Length::Fill)
                .into(),
                false => value.into(),
            };
            // Only text has a case; the other lines keep its room.
            let case: Element<'_, FilterMessage> = match is_text(c) {
                true => checkbox(c.case_sensitive)
                    .label("Aa")
                    .on_toggle(move |on| FilterMessage::CaseSensitive(i, on))
                    .into(),
                false => Space::new().into(),
            };
            let case = container(case).width(match any_text {
                true => crate::fonts::scaled(44.0),
                false => 0.0,
            });
            let mut remove = button(text("✕")).style(button::text);
            if self.conditions.len() > 1 {
                remove = remove.on_press(FilterMessage::Remove(i));
            }
            list = list.push(
                row![
                    pick_list(self.columns.clone(), Some(c.column.clone()), move |col| {
                        FilterMessage::Column(i, col)
                    })
                    .width(160),
                    pick_list(ops, Some(Labeled(c.op)), move |op: Labeled<FilterOp>| {
                        FilterMessage::Op(i, op.0)
                    })
                    .width(190),
                    value,
                    case,
                    remove,
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        let mut body = column![
            text(tr("ST_DLG_FILTER_TITLE")).size(crate::fonts::scaled(20.0)),
            row![
                text(tr("ST_DLG_FILTER_KEEP_MATCHING")),
                pick_list(
                    [Matching::All, Matching::Any],
                    Some(self.matching),
                    FilterMessage::Matching
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            scrollable(list).height(Length::Shrink),
            button(text(tr("ST_DLG_FILTER_ADD")))
                .style(button::text)
                .on_press(FilterMessage::Add),
            text(tr("ST_DLG_FILTER_NOTE")).color(tokens.muted_text),
        ]
        .spacing(14);
        if let Some(error) = &self.error {
            body = body.push(text(error).style(iced::widget::text::danger));
        }
        body = body.push(buttons(
            "ST_COMMON_OK",
            FilterMessage::Cancel,
            FilterMessage::Apply,
        ));
        card(body.into(), tokens, 720.0)
    }
}

/// Whether `column` of `schema` has a type `test` holds for.
fn column_is(schema: &SchemaRef, column: &str, test: impl Fn(&DataType) -> bool) -> bool {
    schema
        .field_with_name(column)
        .is_ok_and(|f| test(f.data_type()))
}

/// A new condition on `column`: equal to a value to type, or to true.
fn new_condition(schema: &SchemaRef, column: String) -> Condition {
    let value = match column_is(schema, &column, |t| *t == DataType::Boolean) {
        true => BOOLS[0],
        false => "",
    };
    Condition {
        column,
        op: FilterOp::Equals,
        value: value.to_owned(),
        case_sensitive: false,
    }
}

impl StepDialog for FilterDialog {
    fn update(&mut self, message: StepMessage) -> Option<Vec<Op>> {
        let StepMessage::Filter(message) = message else {
            return None;
        };
        FilterDialog::update(self, message).map(|f| vec![self.step(&f)])
    }

    fn cancels(&self, message: &StepMessage) -> bool {
        matches!(message, StepMessage::Filter(FilterMessage::Cancel))
    }

    fn view(&self, tokens: Tokens) -> Element<'_, StepMessage> {
        FilterDialog::view(self, tokens).map(StepMessage::Filter)
    }

    fn set_error(&mut self, error: Banner) -> Option<Banner> {
        FilterDialog::set_error(self, error.text);
        None
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use veta_core::arrow::datatypes::{Field, Schema};

    use super::*;

    #[test]
    fn true_false_columns_start_with_true() {
        let schema = Arc::new(Schema::new(vec![
            Field::new("name", DataType::Utf8, true),
            Field::new("flag", DataType::Boolean, true),
        ]));
        let mut dialog = FilterDialog::new(schema, Some("flag".into()));
        let formula = |dialog: &mut FilterDialog| match StepDialog::update(
            dialog,
            StepMessage::Filter(FilterMessage::Apply),
        )
        .as_deref()
        {
            Some([Op::Filter { condition }]) => condition.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(formula(&mut dialog), "[flag] = \"true\"");
        // To a text column and back: each starts with its own value, and
        // an operator that fits.
        dialog.update(FilterMessage::Column(0, "name".into()));
        assert_eq!(dialog.conditions[0].value, "");
        dialog.update(FilterMessage::Op(0, FilterOp::Contains));
        dialog.update(FilterMessage::Value(0, "tr".into()));
        dialog.update(FilterMessage::Column(0, "flag".into()));
        assert_eq!(dialog.conditions[0].op, FilterOp::Equals);
        assert_eq!(formula(&mut dialog), "[flag] = \"true\"");
        dialog.update(FilterMessage::Value(0, "false".into()));
        dialog.update(FilterMessage::Add);
        assert_eq!(dialog.conditions[1].value, "true");
        assert_eq!(dialog.conditions[0].value, "false");
    }
}
