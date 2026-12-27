//! Preview of a step on the first rows of the columns it reads: the
//! columns it makes, beside them (#335). Quick enough to compute as the
//! user types.

use veta_core::DataFrame;
use veta_core::arrow::array::{Array, RecordBatch, UInt64Array};
use veta_core::arrow::compute::take_record_batch;
use veta_core::recipe::apply_steps;

use super::*;
use crate::panes::{preview_height, preview_table};
use iced::widget::column;

/// Rows shown.
const ROWS: usize = 5;
/// Most columns shown of those read, and of those made: the first ones and
/// the last.
const COLUMNS: usize = 4;

/// Columns as text: their names, and their values by row.
#[derive(Debug, Clone, Default)]
struct Cells {
    names: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
}

/// The first rows with a value in the columns a step reads, and what the
/// step makes of them.
#[derive(Debug, Clone)]
pub struct SamplePreview {
    input: Option<DataFrame>,
    /// Row numbers of the rows shown.
    numbers: Vec<u64>,
    read: Cells,
    /// `None` while the dialog's fields aren't valid.
    made: Option<Cells>,
}

impl SamplePreview {
    /// `sample`: the first rows (from 0) of the columns the step reads.
    pub fn new(sample: &RecordBatch) -> Self {
        let numbers: Vec<u64> = (0..sample.num_rows())
            .filter(|&row| sample.columns().iter().any(|c| c.is_valid(row)))
            .take(ROWS)
            .map(|row| row as u64)
            .collect();
        let picked = take_record_batch(sample, &UInt64Array::from(numbers.clone())).ok();
        Self {
            read: picked.as_ref().and_then(cells).unwrap_or_default(),
            input: picked.and_then(|b| DataFrame::from_batches(b.schema(), vec![b]).ok()),
            numbers,
            made: None,
        }
    }

    /// Shows what `step` makes; nothing if there is none, or it fails.
    pub fn update(&mut self, step: Option<Op>) {
        self.made = step.zip(self.input.as_ref()).and_then(|(step, input)| {
            let made = apply_steps(input, &[step]).ok()?;
            cells(&made.rows(0..ROWS).ok()?)
        });
    }

    /// The preview, always as tall as its rows make it, so the buttons
    /// below stay where they are.
    pub fn view<'a, M: 'a>(&'a self, tokens: Tokens) -> Element<'a, M> {
        container(self.content(tokens))
            .height(preview_height(ROWS))
            .into()
    }

    fn content<'a, M: 'a>(&'a self, tokens: Tokens) -> Element<'a, M> {
        let muted = |tag: &str| {
            text(tr(tag))
                .size(crate::fonts::scaled(12.0))
                .color(tokens.muted_text)
        };
        if self.numbers.is_empty() {
            return muted("ST_DLG_PREVIEW_NO_ROWS").into();
        }
        let Some(made) = &self.made else {
            return muted("ST_DLG_PREVIEW_FIRST_EMPTY").into();
        };
        let mut header = vec![tr("ST_DLG_PREVIEW_ROW")];
        let mut rows: Vec<Vec<String>> = self.numbers.iter().map(|n| vec![n.to_string()]).collect();
        // The columns read are muted, those made aren't.
        let mut looks = vec![(Length::Fixed(48.0), tokens.muted_text)];
        for (cells, color) in [(&self.read, tokens.muted_text), (made, tokens.text)] {
            for i in shown(cells.names.len()) {
                let Some(i) = i else {
                    header.push("…".into());
                    rows.iter_mut().for_each(|r| r.push("…".into()));
                    looks.push((Length::Fixed(16.0), color));
                    continue;
                };
                header.push(cells.names[i].clone());
                for (row, values) in rows.iter_mut().zip(&cells.rows) {
                    row.push(values[i].clone().unwrap_or_else(|| "null".into()));
                }
                looks.push((Length::Fill, color));
            }
        }
        column![
            muted("ST_DLG_PREVIEW_FIRST"),
            preview_table(header, rows, &looks, tokens)
        ]
        .spacing(4)
        .into()
    }

    /// The names and the first row, for tests: `a → a.0, a.1: x-y → x, y`.
    #[cfg(test)]
    pub fn summary(&self) -> String {
        let Some(made) = &self.made else {
            return "none".into();
        };
        let first = |cells: &Cells| {
            let row = cells.rows.first().into_iter().flatten();
            let values: Vec<&str> = row.map(|v| v.as_deref().unwrap_or("null")).collect();
            values.join(", ")
        };
        format!(
            "{} → {}: {} → {}",
            self.read.names.join(", "),
            made.names.join(", "),
            first(&self.read),
            first(made)
        )
    }
}

fn cells(batch: &RecordBatch) -> Option<Cells> {
    let schema = batch.schema();
    Some(Cells {
        names: schema.fields().iter().map(|f| f.name().clone()).collect(),
        rows: veta_core::display::format_batch(batch).ok()?,
    })
}

/// Which of `n` columns to show; `None` stands for those left out.
fn shown(n: usize) -> Vec<Option<usize>> {
    match n <= COLUMNS {
        true => (0..n).map(Some).collect(),
        false => (0..COLUMNS - 1)
            .map(Some)
            .chain([None, Some(n - 1)])
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use veta_core::arrow::array::{ArrayRef, StringArray};
    use veta_core::transforms::split::SplitBy;

    #[test]
    fn first_rows_with_a_value() {
        let values = vec![None, Some("a-b-c"), None, Some("d")];
        let column: ArrayRef = Arc::new(StringArray::from(values));
        let sample = RecordBatch::try_from_iter([("x", column)]).unwrap();
        let mut preview = SamplePreview::new(&sample);
        assert_eq!(preview.numbers, [1, 3]);
        let split = |delimiter: &str| Op::Split {
            column: "x".into(),
            by: SplitBy::Delimiter {
                delimiter: delimiter.into(),
                parts: 2,
            },
            keep: None,
        };
        preview.update(Some(split("-")));
        assert_eq!(preview.summary(), "x → x.0, x.1: a-b-c → a, b-c");
        // Not valid (no delimiter): nothing to show.
        preview.update(Some(split("")));
        assert_eq!(preview.summary(), "none");
    }

    #[test]
    fn many_columns_leave_out_the_middle() {
        assert_eq!(shown(2), [Some(0), Some(1)]);
        assert_eq!(shown(9), [Some(0), Some(1), Some(2), None, Some(8)]);
    }
}
