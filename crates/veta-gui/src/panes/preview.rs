//! Live preview of a formula (#236): its values for a few rows, beside the
//! columns it reads, computed on another thread once typing pauses. Only
//! those rows are computed (the frame is read lazily), with a few around
//! them for differences and rolling windows (#238); a formula whose rows
//! need every row (totals, ranks, running values) gets a note instead.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use iced::widget::text::LineHeight;
use iced::widget::{column, container, row};
use iced::{Color, Element, Length};
use veta_core::arrow::array::RecordBatch;
use veta_core::{DataFrame, Invalid};

use crate::fonts::{bold, text};
use crate::i18n::errors::error_text;
use crate::i18n::{tr, tr_with};
use crate::settings::theme::Tokens;

/// Rows previewed.
pub const PREVIEW_ROWS: usize = 8;
/// How long typing must pause before the preview is computed.
const PAUSE: Duration = Duration::from_millis(150);
/// Between the preview's lines.
const SPACING: f32 = 2.0;
/// Grid text of a null.
const NULL_TEXT: &str = "null";

/// What the preview shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Rows from `first` (from 0): the columns read, then the result.
    Rows {
        first: usize,
        columns: Vec<String>,
        rows: Vec<Vec<Option<String>>>,
    },
    /// The formula needs every row: computed when applied.
    EveryRow,
    Failed(String),
}

/// The rows a preview reads.
#[derive(Debug, Clone)]
struct Source {
    /// The input of the formula's step.
    frame: DataFrame,
    /// The first row in sight.
    first_row: usize,
    /// Whether the input is the data shown (else an earlier step's).
    in_sight: bool,
}

/// A formula box's preview.
#[derive(Debug, Clone, Default)]
pub struct Preview {
    source: Option<Source>,
    /// Numbers requests; only the latest one's outcome is shown.
    generation: u64,
    latest: Arc<AtomicU64>,
    /// The formula to compute next.
    pending: Option<String>,
    shown: Option<Outcome>,
    /// The formula changed since `shown` (and isn't valid yet).
    stale: bool,
    /// The formula as it stands has an error: what is shown is the last
    /// valid one's (#319).
    invalid: bool,
    /// The result is a filter's condition.
    filter: bool,
}

/// A preview to compute, on another thread.
#[derive(Debug)]
pub struct PreviewJob {
    pub generation: u64,
    latest: Arc<AtomicU64>,
    source: Source,
    formula: String,
}

impl Preview {
    /// A preview of rows of `frame` from `first_row` (`in_sight`: the rows
    /// the grid shows).
    pub fn new(frame: DataFrame, first_row: usize, in_sight: bool) -> Self {
        Self {
            source: Some(Source {
                frame,
                first_row,
                in_sight,
            }),
            ..Self::default()
        }
    }

    /// Shows true/false as kept or not.
    pub fn for_filter(mut self) -> Self {
        self.filter = true;
        self
    }

    /// The formula changed to `formula`, which is `valid` (parses, with a
    /// type that fits): computes it, or marks what is shown as old.
    pub fn request(&mut self, formula: &str, valid: bool) {
        if self.source.is_none() {
            return;
        }
        self.stale = true;
        self.invalid = !valid;
        self.generation += 1;
        self.latest.store(self.generation, Ordering::Relaxed);
        self.pending = valid.then(|| formula.to_owned());
        if formula.trim().is_empty() {
            self.shown = None;
        }
    }

    /// The computation the last request asks for, once.
    pub fn job(&mut self) -> Option<PreviewJob> {
        Some(PreviewJob {
            generation: self.generation,
            latest: self.latest.clone(),
            source: self.source.clone()?,
            formula: self.pending.take()?,
        })
    }

    /// Request `generation` computed `outcome`.
    pub fn done(&mut self, generation: u64, outcome: Outcome) {
        if generation == self.generation {
            self.shown = Some(outcome);
            self.stale = false;
        }
    }

    #[cfg(test)]
    pub fn shown(&self) -> Option<&Outcome> {
        self.shown.as_ref()
    }

    /// The preview, always as tall as its rows make it, so the buttons
    /// below stay where they are (#351).
    pub fn view<'a, M: 'a>(&'a self, tokens: Tokens) -> Element<'a, M> {
        let Some(source) = &self.source else {
            return column![].into();
        };
        container(self.content(source, tokens))
            .height(preview_height(PREVIEW_ROWS))
            .into()
    }

    fn content<'a, M: 'a>(&'a self, source: &Source, tokens: Tokens) -> Element<'a, M> {
        let muted = |s: String| {
            text(s)
                .size(crate::fonts::scaled(12.0))
                .color(tokens.muted_text)
        };
        let Some(shown) = &self.shown else {
            return muted(tr("ST_DLG_PREVIEW_EMPTY")).into();
        };
        let (columns, rows, first) = match shown {
            Outcome::EveryRow => return muted(tr("ST_DLG_PREVIEW_EVERY_ROW")).into(),
            Outcome::Failed(e) => return muted(e.clone()).into(),
            Outcome::Rows { rows, .. } if rows.is_empty() => {
                return muted(tr("ST_DLG_PREVIEW_NO_ROWS")).into();
            }
            Outcome::Rows {
                first,
                columns,
                rows,
            } => (columns, rows, *first),
        };
        let range = format!("{}–{}", first, first + rows.len() - 1);
        let title = match (self.invalid, source.in_sight) {
            (true, _) => tr("ST_DLG_PREVIEW_LAST_VALID"),
            (false, true) => tr_with("ST_DLG_PREVIEW_IN_SIGHT", &[("rows", &range)]),
            (false, false) => tr_with("ST_DLG_PREVIEW_BEFORE_STEP", &[("rows", &range)]),
        };
        let color = match self.stale {
            true => tokens.muted_text,
            false => tokens.text,
        };
        let result = match self.filter {
            true => tr("ST_DLG_PREVIEW_KEPT"),
            false => tr("ST_DLG_PREVIEW_RESULT"),
        };
        let header = std::iter::once(tr("ST_DLG_PREVIEW_ROW"))
            .chain(columns.iter().map(|c| veta_core::expr::column_ref(c)))
            .chain([result]);
        // The row number, the columns read, the result (twice as wide).
        let looks: Vec<(Length, Color)> = std::iter::once(Length::Fixed(48.0))
            .chain(columns.iter().map(|_| Length::Fill))
            .chain([Length::FillPortion(2)])
            .map(|width| (width, color))
            .collect();
        let rows = rows.iter().enumerate().map(|(i, values)| {
            let values = values.iter().map(|v| v.as_deref().unwrap_or(NULL_TEXT));
            std::iter::once((first + i).to_string())
                .chain(values.map(str::to_owned))
                .collect()
        });
        let table = preview_table(header.collect(), rows.collect(), &looks, tokens);
        column![muted(title), table].spacing(2.0 * SPACING).into()
    }
}

/// The height of a preview of `rows` rows: a title, the header and the
/// rows, as spaced here.
pub fn preview_height(rows: usize) -> f32 {
    let size = crate::fonts::scaled(12.0).into();
    let line = LineHeight::default().to_absolute(size).0;
    (rows + 2) as f32 * (line + SPACING) + SPACING
}

/// A small table of `rows` under `header`; `looks` has each column's width
/// and text color.
pub fn preview_table<'a, M: 'a>(
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    looks: &[(Length, Color)],
    tokens: Tokens,
) -> Element<'a, M> {
    let line = |cells: Vec<String>, header: bool| {
        row(cells.into_iter().zip(looks).map(|(s, &(width, color))| {
            let t = text(s)
                .size(crate::fonts::scaled(12.0))
                .wrapping(iced::widget::text::Wrapping::None);
            let t = match header {
                true => t.font(bold()).color(tokens.muted_text),
                false => t.color(color),
            };
            container(t).width(width).clip(true).into()
        }))
        .spacing(8)
    };
    let mut table = column![line(header, true)].spacing(SPACING);
    for cells in rows {
        table = table.push(line(cells, false));
    }
    table.into()
}

impl PreviewJob {
    /// Waits for typing to pause, then computes the preview, unless a
    /// newer request came meanwhile (`None`).
    pub fn run(self) -> Option<Outcome> {
        std::thread::sleep(PAUSE);
        if self.latest.load(Ordering::Relaxed) != self.generation {
            return None;
        }
        Some(
            self.compute()
                .unwrap_or_else(|e| Outcome::Failed(error_text(&e))),
        )
    }

    fn compute(&self) -> veta_core::Result<Outcome> {
        let frame = self.source.frame.lazy();
        let schema = frame.schema();
        let expr = veta_core::expr::parse(&self.formula, &schema)?;
        if expr.reads_every_row(&schema) {
            return Ok(Outcome::EveryRow);
        }
        let columns: Vec<String> = expr
            .columns()
            .into_iter()
            .filter(|c| schema.index_of(c).is_ok())
            .collect();
        // A name no column has, for the result.
        let mut name = "=".to_owned();
        while schema.index_of(&name).is_ok() {
            name.push('=');
        }
        let computed = frame.apply_formula(&name, expr, Invalid::Nan)?;
        let mut first = self.source.first_row;
        let mut batch = computed.rows(window(first))?;
        if batch.num_rows() == 0 && first > 0 {
            first = 0;
            batch = computed.rows(window(first))?;
        }
        let shown = columns.iter().chain([&name]).map(|c| {
            let i = batch.schema().index_of(c).unwrap_or(0);
            (c.clone(), batch.column(i).clone())
        });
        let shown = RecordBatch::try_from_iter(shown).map_err(veta_core::Error::from)?;
        Ok(Outcome::Rows {
            first,
            columns,
            rows: veta_core::display::format_batch(&shown)?,
        })
    }
}

fn window(first: usize) -> Range<usize> {
    first..first + PREVIEW_ROWS
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use veta_core::arrow::array::{Float64Array, StringArray};
    use veta_core::arrow::datatypes::{DataType, Field, Schema};

    use super::*;

    fn frame() -> DataFrame {
        let schema = Arc::new(Schema::new(vec![
            Field::new("x", DataType::Float64, true),
            Field::new("name", DataType::Utf8, true),
        ]));
        let x: Vec<f64> = (0..20).map(f64::from).collect();
        let names: Vec<String> = (0..20).map(|i| format!("n{i}")).collect();
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(Float64Array::from(x)),
                Arc::new(StringArray::from(names)),
            ],
        )
        .unwrap();
        DataFrame::from_batches(schema, vec![batch]).unwrap()
    }

    fn outcome(preview: &mut Preview, formula: &str) -> Option<Outcome> {
        preview.request(formula, true);
        let job = preview.job()?;
        let generation = job.generation;
        let outcome = job.run()?;
        preview.done(generation, outcome.clone());
        Some(outcome)
    }

    #[test]
    fn rows_from_the_first_in_sight() {
        let mut preview = Preview::new(frame(), 15, true);
        let Some(Outcome::Rows {
            first,
            columns,
            rows,
        }) = outcome(&mut preview, "[x] * 2 & name")
        else {
            panic!("no rows");
        };
        assert_eq!((first, columns), (15, vec!["x".into(), "name".into()]));
        // Up to the last row.
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], ["15.0", "n15", "30.0n15"].map(|s| Some(s.into())));
        assert!(matches!(
            preview.shown(),
            Some(Outcome::Rows { first: 15, .. })
        ));
    }

    #[test]
    fn past_the_end_from_the_top() {
        let mut preview = Preview::new(frame(), 50, true);
        let outcome = outcome(&mut preview, "x + 1");
        assert!(
            matches!(outcome, Some(Outcome::Rows { first: 0, ref rows, .. }) if rows.len() == PREVIEW_ROWS)
        );
    }

    #[test]
    fn notes_formulas_over_every_row_and_previews_windows() {
        let mut preview = Preview::new(frame(), 0, true);
        assert_eq!(outcome(&mut preview, "rank(x)"), Some(Outcome::EveryRow));
        assert_eq!(
            outcome(&mut preview, "x - mean(x)"),
            Some(Outcome::EveryRow)
        );
        // Windows only need the rows around.
        let Some(Outcome::Rows { rows, .. }) = outcome(&mut preview, "rolling_sum(x, 3)") else {
            panic!("no rows");
        };
        let sums: Vec<_> = rows.iter().map(|r| r[1].clone()).collect();
        assert_eq!(sums[..3], [None, None, Some("3.0".into())]);
    }

    #[test]
    fn only_the_latest_request_computes() {
        let mut preview = Preview::new(frame(), 0, true);
        preview.request("x + 1", true);
        let old = preview.job().unwrap();
        preview.request("x + 2", true);
        assert_eq!(old.run(), None);
        // Invalid formulas ask for nothing; what is shown stays.
        preview.request("x +", false);
        assert!(preview.job().is_none());
    }
}
