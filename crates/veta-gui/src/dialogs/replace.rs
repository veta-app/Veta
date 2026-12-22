//! Replace values in a column.

use super::*;
use crate::app::Banner;
use crate::i18n::model::quoted;
use iced::widget::column;

/// Replace values in a column.
#[derive(Debug, Clone)]
pub struct ReplaceDialog {
    column: String,
    text_column: bool,
    find: String,
    find_null: bool,
    with: String,
    with_null: bool,
    whole_cell: bool,
    case_sensitive: bool,
    error: Option<String>,
    /// The first rows of the column, to show what matches.
    sample: ArrayRef,
    /// `None` until there is a value to find that fits the column.
    preview: Option<ReplacePreview>,
}

#[derive(Debug, Clone)]
pub enum ReplaceMessage {
    Find(String),
    FindNull(bool),
    With(String),
    WithNull(bool),
    WholeCell(bool),
    CaseSensitive(bool),
    Apply,
    Cancel,
}

impl ReplaceDialog {
    /// A dialog for `column`, whose first values are `sample`. `replace`
    /// fills it in when editing a step.
    pub fn new(column: String, sample: ArrayRef, replace: Option<&Replace>) -> Self {
        let mut dialog = Self {
            column,
            text_column: is_text(sample.data_type()),
            find: replace.and_then(|r| r.find.clone()).unwrap_or_default(),
            find_null: replace.is_some_and(|r| r.find.is_none()),
            with: replace.and_then(|r| r.with.clone()).unwrap_or_default(),
            with_null: replace.is_some_and(|r| r.with.is_none()),
            whole_cell: replace.is_some_and(|r| r.whole_cell),
            case_sensitive: replace.is_none_or(|r| r.case_sensitive),
            error: None,
            sample,
            preview: None,
        };
        dialog.refresh();
        dialog
    }

    fn replace(&self) -> Replace {
        Replace {
            column: self.column.clone(),
            find: (!self.find_null).then(|| self.find.clone()),
            with: (!self.with_null).then(|| self.with.clone()),
            whole_cell: self.whole_cell || !self.text_column,
            case_sensitive: self.case_sensitive,
        }
    }

    fn refresh(&mut self) {
        let ready = self.find_null || !self.find.is_empty();
        self.preview = match ready {
            true => self.replace().preview(&self.sample).ok(),
            false => None,
        };
    }

    /// How many of the first rows match, with an example.
    pub(crate) fn summary(&self) -> Option<String> {
        let p = self.preview.as_ref()?;
        let Some((before, after)) = &p.example else {
            return Some(match p.checked {
                0 => tr("ST_DLG_CAST_NO_ROWS"),
                n => tr_with("ST_DLG_REPLACE_NO_MATCH", &[("n", &n)]),
            });
        };
        let shown = |v: &Option<String>| match v {
            Some(v) => quoted(&veta_fmt::abbreviate(v, 40)),
            None => "null".into(),
        };
        Some(tr_with(
            "ST_DLG_REPLACE_MATCHES",
            &[
                ("matched", &p.matched),
                ("n", &p.checked),
                ("before", &shown(before)),
                ("after", &shown(after)),
            ],
        ))
    }

    pub fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn update(&mut self, message: ReplaceMessage) -> Option<Replace> {
        self.error = None;
        match message {
            ReplaceMessage::Find(t) => self.find = t,
            ReplaceMessage::FindNull(on) => self.find_null = on,
            ReplaceMessage::With(t) => self.with = t,
            ReplaceMessage::WithNull(on) => self.with_null = on,
            ReplaceMessage::WholeCell(on) => self.whole_cell = on,
            ReplaceMessage::CaseSensitive(on) => self.case_sensitive = on,
            ReplaceMessage::Cancel => {}
            ReplaceMessage::Apply => return Some(self.replace()),
        }
        self.refresh();
        None
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, ReplaceMessage> {
        let mut find = text_input(&tr("ST_DLG_REPLACE_FIND_PLACEHOLDER"), &self.find).id(NAME_ID);
        if !self.find_null {
            find = find
                .on_input(ReplaceMessage::Find)
                .on_submit(ReplaceMessage::Apply);
        }
        let mut with = text_input(&tr("ST_DLG_REPLACE_WITH"), &self.with);
        if !self.with_null {
            with = with
                .on_input(ReplaceMessage::With)
                .on_submit(ReplaceMessage::Apply);
        }
        let mut body = column![
            text(tr_with("ST_DLG_REPLACE_TITLE", &[("column", &self.column)]))
                .size(crate::fonts::scaled(20.0)),
            row![
                text(tr("ST_DLG_REPLACE_FIND")).width(80),
                find,
                checkbox(self.find_null)
                    .label("null")
                    .on_toggle(ReplaceMessage::FindNull),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            row![
                text(tr("ST_DLG_REPLACE_WITH")).width(80),
                with,
                checkbox(self.with_null)
                    .label("null")
                    .on_toggle(ReplaceMessage::WithNull),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(14);
        if self.text_column && !self.find_null {
            body = body.push(
                checkbox(self.whole_cell)
                    .label(tr("ST_DLG_REPLACE_WHOLE_CELL"))
                    .on_toggle(ReplaceMessage::WholeCell),
            );
            body = body.push(
                checkbox(self.case_sensitive)
                    .label(tr("ST_DLG_REPLACE_MATCH_CASE"))
                    .on_toggle(ReplaceMessage::CaseSensitive),
            );
        }
        if let Some(summary) = self.summary() {
            body = body.push(text(summary).color(tokens.muted_text));
        }
        if let Some(error) = &self.error {
            body = body.push(text(error).style(iced::widget::text::danger));
        } else if !self.text_column {
            body = body.push(text(tr("ST_DLG_REPLACE_TYPED_NOTE")).color(tokens.muted_text));
        }
        body = body.push(buttons(
            "ST_COMMON_OK",
            ReplaceMessage::Cancel,
            ReplaceMessage::Apply,
        ));
        card(body.into(), tokens, 480.0)
    }
}

impl StepDialog for ReplaceDialog {
    fn update(&mut self, message: StepMessage) -> Option<Vec<Op>> {
        let StepMessage::Replace(message) = message else {
            return None;
        };
        ReplaceDialog::update(self, message).map(|r| {
            vec![Op::Replace {
                column: r.column,
                find: r.find,
                with: r.with,
                whole_cell: r.whole_cell,
                case_sensitive: r.case_sensitive,
            }]
        })
    }

    fn cancels(&self, message: &StepMessage) -> bool {
        matches!(message, StepMessage::Replace(ReplaceMessage::Cancel))
    }

    fn view(&self, tokens: Tokens) -> Element<'_, StepMessage> {
        ReplaceDialog::view(self, tokens).map(StepMessage::Replace)
    }

    fn set_error(&mut self, error: Banner) -> Option<Banner> {
        ReplaceDialog::set_error(self, error.text);
        None
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
