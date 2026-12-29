//! The types given to columns: those of an imported file, and what is
//! made of the values a cast didn't convert, once counted (decisions 102
//! and 146).

use veta_core::arrow::datatypes::Schema;
use veta_core::convert::CsvOptions;
use veta_core::recipe::Op;
use veta_core::transforms::cast::Cast;
use veta_core::values::is_text;
use veta_core::{DataFrame, OnError, Progress, Result};

use super::{Command, ComputeJob, Document};

/// A step just added or changed that casts columns, whose values that
/// didn't convert are counted. An error column without any is dropped.
#[derive(Debug, Clone)]
pub(super) struct ErrorCheck {
    /// The document's frame with the step.
    frame: DataFrame,
    step: usize,
    /// The step's input, to count on.
    input: DataFrame,
    casts: Vec<Cast>,
}

/// Values that didn't convert, by column.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Unconverted {
    /// Kept as text in an error column.
    pub(crate) kept: Vec<(String, u64)>,
    /// Null now.
    pub(crate) null: Vec<(String, u64)>,
}

/// The casts of a step that converts columns.
fn casts_of(step: &Op) -> Option<Vec<Cast>> {
    match step.clone() {
        Op::Cast {
            column,
            to,
            options,
        } => Some(vec![Cast {
            column,
            to,
            options,
        }]),
        Op::CastColumns { casts } => Some(casts),
        _ => None,
    }
}

/// `step` with `casts` instead of its own.
fn with_casts(step: &Op, mut casts: Vec<Cast>) -> Op {
    match (step, casts.pop()) {
        (Op::Cast { .. }, Some(cast)) => Op::Cast {
            column: cast.column,
            to: cast.to,
            options: cast.options,
        },
        (_, last) => {
            casts.extend(last);
            Op::CastColumns { casts }
        }
    }
}

/// Whether the values `cast` doesn't convert are to be counted: not when
/// they stop it, and everything converts to text.
fn is_counted(cast: &Cast) -> bool {
    match cast.options.on_error {
        OnError::ErrorColumn => true,
        OnError::Null => !is_text(&cast.to),
        OnError::Fail => false,
    }
}

/// Makes up what `casts` (on columns of `input`) do with values that don't
/// convert, now that those counted had `failures` of them: an error column
/// that would be empty is dropped, and the cast stops on such values
/// instead. One whose name is taken can't be made: its values become null.
fn settle(casts: &mut [Cast], failures: &[u64], input: &Schema) -> Unconverted {
    let mut found = Unconverted::default();
    let counted = casts.iter_mut().filter(|c| is_counted(c));
    for (cast, &values) in counted.zip(failures) {
        let kept = cast.options.on_error == OnError::ErrorColumn;
        let taken = kept && input.index_of(&cast.error_column()).is_ok();
        cast.options.on_error = match (kept, values) {
            (true, 0) => OnError::Fail,
            (true, _) if !taken => OnError::ErrorColumn,
            _ => OnError::Null,
        };
        if values > 0 {
            let columns = match kept && !taken {
                true => &mut found.kept,
                false => &mut found.null,
            };
            columns.push((cast.column.clone(), values));
        }
    }
    found
}

/// How to read a file that is imported.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ImportSource {
    /// As text, then `casts` as a step of its own.
    Csv {
        options: CsvOptions,
        casts: Vec<Cast>,
    },
    /// Its texts as such, then `casts` as a step of its own.
    Json { casts: Vec<Cast> },
}

impl Document {
    /// Gives columns their types with a step, run now with `progress`:
    /// what the import of a text file ends with.
    pub(super) fn give_types(
        &mut self,
        mut casts: Vec<Cast>,
        progress: &Progress,
    ) -> Result<Unconverted> {
        if casts.is_empty() {
            return Ok(Unconverted::default());
        }
        let counted: Vec<Cast> = casts.iter().filter(|c| is_counted(c)).cloned().collect();
        let failures = match counted.is_empty() {
            true => Vec::new(),
            false => self.frame.with_progress(progress).cast_failures(&counted)?,
        };
        let found = settle(&mut casts, &failures, &self.frame.schema());
        self.execute(Command::AddStep(Op::CastColumns { casts }))?;
        // Counted already.
        self.drop_check();
        self.frame.with_progress(progress).run_pending_steps()?;
        Ok(found)
    }

    /// If step `step`, just added or changed, casts columns, counts the
    /// values it doesn't convert ([`Self::check_job`]).
    pub(super) fn check_errors(&mut self, step: usize) {
        self.error_check = self
            .steps
            .get(step)
            .and_then(casts_of)
            .filter(|casts| casts.iter().any(is_counted) && self.evaluated_steps() >= step)
            .map(|casts| ErrorCheck {
                frame: self.frame.clone(),
                step,
                input: self.frame_at(step),
                casts,
            });
    }

    /// Counting the values the casts just added or changed don't convert,
    /// while the document is still as that left it.
    pub(crate) fn check_job(&self) -> Option<ComputeJob> {
        let check = self.error_check.as_ref()?;
        self.wants_check(&check.input).then(|| ComputeJob {
            frame: check.input.clone(),
            step: check.step,
            count: Some(
                check
                    .casts
                    .iter()
                    .filter(|c| is_counted(c))
                    .cloned()
                    .collect(),
            ),
        })
    }

    /// Forgets the count (it failed or was cancelled): error columns stay.
    pub(crate) fn drop_check(&mut self) {
        self.error_check = None;
    }

    /// Whether the count on `input` is still wanted.
    pub(crate) fn wants_check(&self, input: &DataFrame) -> bool {
        self.error_check
            .as_ref()
            .is_some_and(|c| c.frame.is_same(&self.frame) && c.input.is_same(input))
    }

    /// Takes the count of values that didn't convert, and settles the casts
    /// with it as part of the same change (undone with it).
    pub(crate) fn settle_check(&mut self, failures: &[u64]) -> Unconverted {
        let Some(check) = self.error_check.take() else {
            return Unconverted::default();
        };
        if !check.frame.is_same(&self.frame) {
            return Unconverted::default();
        }
        let mut casts = check.casts.clone();
        let found = settle(&mut casts, failures, &check.input.schema());
        if casts != check.casts
            && let Some(step) = self.steps.get(check.step)
        {
            let settled = with_casts(step, casts);
            let place = self.frame_step(check.step);
            let frame = self
                .frame
                .undo()
                .and_then(|before| match place < before.num_steps() {
                    true => before.edit_step(place, |input| settled.apply(input)),
                    false => settled.apply(&before),
                });
            if let Ok(frame) = frame {
                self.set_frame(frame);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use veta_core::CastOptions;
    use veta_core::arrow::array::{ArrayRef, RecordBatch, StringArray};
    use veta_core::arrow::datatypes::DataType;

    fn document(columns: &[(&str, [&str; 2])]) -> Document {
        let columns = columns.iter().map(|(name, values)| {
            let values: ArrayRef = Arc::new(StringArray::from(values.to_vec()));
            (*name, values)
        });
        let batch = RecordBatch::try_from_iter(columns).unwrap();
        let frame = DataFrame::from_batches(batch.schema(), vec![batch]).unwrap();
        Document::imported("t.csv".as_ref(), frame)
    }

    fn cast(column: &str, to: DataType, on_error: OnError) -> Cast {
        let options = CastOptions {
            on_error,
            ..CastOptions::default()
        };
        Cast::new(column, to, &options)
    }

    fn on_errors(doc: &Document, step: usize) -> Vec<OnError> {
        let casts = casts_of(&doc.steps()[step]).unwrap();
        casts.iter().map(|c| c.options.on_error).collect()
    }

    /// Runs the count asked for, and settles the casts with it.
    fn check(doc: &mut Document) -> Unconverted {
        let failures = doc.check_job().unwrap().run(&mut |_| true).unwrap();
        doc.settle_check(&failures)
    }

    #[test]
    fn imported_columns_get_their_types_in_a_step() {
        let mut doc = document(&[
            ("fits", ["1", "2"]),
            ("some", ["1", "x"]),
            ("taken", ["1", "y"]),
            ("taken errors", ["", ""]),
        ]);
        let casts = ["fits", "some", "taken"]
            .map(|c| cast(c, DataType::Int64, OnError::ErrorColumn))
            .to_vec();
        let found = doc.give_types(casts, &Progress::new()).unwrap();
        // Said to be null when its text can't be kept.
        assert_eq!(found.kept, [("some".to_owned(), 1)]);
        assert_eq!(found.null, [("taken".to_owned(), 1)]);
        let expected = [OnError::Fail, OnError::ErrorColumn, OnError::Null];
        assert_eq!(on_errors(&doc, 0), expected);
        assert_eq!(doc.num_columns(), 5);
        assert!(doc.status().is_ready() && doc.check_job().is_none());
        // Undone, the text is there; there is nothing before that.
        assert!(doc.undo() && !doc.can_undo());
        assert_eq!(doc.schema().field(0).data_type(), &DataType::Utf8);

        // Nothing to convert: no step.
        let mut doc = document(&[("a", ["x", "y"])]);
        let found = doc.give_types(Vec::new(), &Progress::new()).unwrap();
        assert_eq!((found, doc.steps().len()), (Unconverted::default(), 0));
    }

    #[test]
    fn a_changed_step_is_counted_and_settled_in_its_place() {
        let mut doc = document(&[("a", ["1", "2"]), ("b", ["3", "x"])]);
        doc.execute(Command::AddStep(Op::CastColumns {
            casts: vec![cast("a", DataType::Int64, OnError::Null)],
        }))
        .unwrap();
        assert_eq!(check(&mut doc), Unconverted::default());
        doc.execute(Command::AddStep(Op::Reverse)).unwrap();
        assert!(doc.check_job().is_none(), "not a cast");

        let casts = ["a", "b"].map(|c| cast(c, DataType::Int64, OnError::ErrorColumn));
        doc.execute(Command::ReplaceStep {
            index: 0,
            step: Op::CastColumns {
                casts: casts.to_vec(),
            },
        })
        .unwrap();
        assert_eq!(doc.num_columns(), 4);
        assert_eq!(check(&mut doc).kept, [("b".to_owned(), 1)]);
        assert_eq!(on_errors(&doc, 0), [OnError::Fail, OnError::ErrorColumn]);
        assert_eq!((doc.steps().len(), doc.num_columns()), (2, 3));

        // One change, undone in one go.
        assert!(doc.undo());
        assert_eq!(on_errors(&doc, 0), [OnError::Null]);
        assert_eq!((doc.steps().len(), doc.num_columns()), (2, 2));
    }
}
