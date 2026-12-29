//! Merge columns into one.

use super::*;
use crate::app::Banner;
use iced::widget::column;

/// Merge columns into one.
#[derive(Debug, Clone)]
pub struct MergeDialog {
    columns: Vec<String>,
    separator: String,
    name: String,
    /// Not for a step whose columns are gone.
    preview: Option<SamplePreview>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum MergeMessage {
    Separator(String),
    Name(String),
    Apply,
    Cancel,
}

impl MergeDialog {
    /// `sample` has the first rows of `columns`, for the preview.
    pub fn new(columns: Vec<String>, sample: Option<&RecordBatch>, merge: Option<&Merge>) -> Self {
        let mut dialog = Self {
            separator: merge.map_or_else(|| " ".into(), |m| m.separator.clone()),
            name: merge.map_or_else(|| tr("ST_DLG_MERGE_DEFAULT_NAME"), |m| m.name.clone()),
            columns,
            preview: sample.map(SamplePreview::new),
            error: None,
        };
        dialog.show_preview();
        dialog
    }

    fn show_preview(&mut self) {
        let step = merge_step(self.merge());
        if let Some(preview) = &mut self.preview {
            preview.update(Some(step));
        }
    }

    #[cfg(test)]
    pub fn preview(&self) -> String {
        self.preview
            .as_ref()
            .map_or_else(String::new, SamplePreview::summary)
    }

    fn merge(&self) -> Merge {
        Merge {
            columns: self.columns.clone(),
            separator: self.separator.clone(),
            name: self.name.trim().to_owned(),
        }
    }

    pub fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn update(&mut self, message: MergeMessage) -> Option<Merge> {
        self.error = None;
        match message {
            MergeMessage::Separator(s) => self.separator = s,
            MergeMessage::Name(n) => self.name = n,
            MergeMessage::Cancel => {}
            MergeMessage::Apply => return Some(self.merge()),
        }
        self.show_preview();
        None
    }

    pub fn view(&self, tokens: Tokens) -> Element<'_, MergeMessage> {
        let mut body = column![
            text(tr("ST_DLG_MERGE_TITLE")).size(crate::fonts::scaled(20.0)),
            text(self.columns.join(", ")).color(tokens.muted_text),
            row![
                text(tr("ST_DLG_CSV_SEPARATOR")).width(90),
                text_input(&tr("ST_DLG_MERGE_NO_SEPARATOR"), &self.separator)
                    .on_input(MergeMessage::Separator)
                    .on_submit(MergeMessage::Apply),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            row![
                text(tr("ST_DLG_NEW_COLUMN")).width(90),
                text_input(&tr("ST_DLG_COLUMN_NAME_PLACEHOLDER"), &self.name)
                    .id(NAME_ID)
                    .on_input(MergeMessage::Name)
                    .on_submit(MergeMessage::Apply),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(tr("ST_DLG_MERGE_NULLS")).color(tokens.muted_text),
        ]
        .spacing(14)
        .push(self.preview.as_ref().map(|p| p.view(tokens)));
        if let Some(error) = &self.error {
            body = body.push(text(error).style(iced::widget::text::danger));
        }
        body = body.push(buttons(
            "ST_COMMON_OK",
            MergeMessage::Cancel,
            MergeMessage::Apply,
        ));
        card(body.into(), tokens, 560.0)
    }
}

fn merge_step(merge: Merge) -> Op {
    Op::MergeColumns {
        columns: merge.columns,
        separator: merge.separator,
        name: merge.name,
    }
}

impl StepDialog for MergeDialog {
    fn update(&mut self, message: StepMessage) -> Option<Vec<Op>> {
        let StepMessage::Merge(message) = message else {
            return None;
        };
        MergeDialog::update(self, message).map(|m| vec![merge_step(m)])
    }

    fn cancels(&self, message: &StepMessage) -> bool {
        matches!(message, StepMessage::Merge(MergeMessage::Cancel))
    }

    fn view(&self, tokens: Tokens) -> Element<'_, StepMessage> {
        MergeDialog::view(self, tokens).map(StepMessage::Merge)
    }

    fn set_error(&mut self, error: Banner) -> Option<Banner> {
        MergeDialog::set_error(self, error.text);
        None
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
