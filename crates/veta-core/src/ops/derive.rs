//! Column operations: steps that make new columns from some input columns,
//! row for row. Each answers which columns it reads, what comes out of a
//! schema and of a batch; the rest (keeping the new columns, deriving them
//! as read while lazy, passing the other columns through) is shared.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use arrow::array::ArrayRef;
use arrow::datatypes::{Field, Schema};
use arrow::record_batch::{RecordBatch, RecordBatchOptions};

use crate::error::{Result, invalid};
use crate::plan::store::Table;
use crate::plan::{Col, Context, Effect, Node, Planned, Step, Task};
use crate::recipe::Op;

/// A step that makes columns from columns, row for row.
pub(crate) trait ColumnOp: fmt::Debug + Send + Sync {
    /// The columns of the input `schema` it reads.
    fn reads(&self, schema: &Schema) -> Vec<String>;

    /// Checks it against `schema` and gives the output fields. Fields not
    /// read keep their place and name; read ones may change, move or go.
    fn fields(&self, schema: &Schema) -> Result<Vec<Field>>;

    /// As [`Step::op`].
    fn op(&self) -> Result<Op>;

    /// The output of `batch`, which holds only the columns read and starts
    /// at row `first_row` of the input; `schema` is [`Self::fields`] of the
    /// batch's schema.
    fn apply(
        &self,
        batch: &RecordBatch,
        schema: &Arc<Schema>,
        first_row: usize,
    ) -> Result<RecordBatch>;

    /// [`Self::apply`] for a batch read from `input`: for operations that
    /// also need every row of it (a formula with a total).
    fn apply_from(
        &self,
        _input: &Arc<Node>,
        batch: &RecordBatch,
        schema: &Arc<Schema>,
        first_row: usize,
    ) -> Result<RecordBatch> {
        self.apply(batch, schema, first_row)
    }

    /// Whether every row is checked when the step runs (a cast that stops
    /// on a value it can't convert): the step is then computed whole, so a
    /// failure shows as a broken step rather than as an error reading
    /// rows. Its output must keep the input's column names.
    fn checks_every_row(&self) -> bool {
        false
    }
}

impl<T: ColumnOp> Step for T {
    fn op(&self) -> Result<Op> {
        ColumnOp::op(self)
    }

    fn plan(&self, input: &Arc<Node>, _context: &Context) -> Result<Planned> {
        let schema = input.schema();
        let output = Schema::new_with_metadata(self.fields(schema)?, schema.metadata().clone());
        let reads = self.reads(schema);
        let read = read_schema(schema, &reads)?;
        let made = self.fields(&read)?;
        let map = output
            .fields()
            .iter()
            .map(|field| match schema.index_of(field.name()) {
                Ok(i) if !reads.contains(field.name()) => Ok(Col::Input(i)),
                _ => made
                    .iter()
                    .position(|f| f.name() == field.name())
                    .map(Col::New)
                    .ok_or_else(|| invalid!(ColumnNotFound, column = field.name())),
            })
            .collect::<Result<Vec<_>>>()?;
        let effect = match self.checks_every_row() {
            true => Effect::Later,
            false => Effect::Derived(map),
        };
        Ok(Planned {
            schema: Arc::new(output),
            effect,
            file: None,
        })
    }

    /// For [`ColumnOp::checks_every_row`]: the new columns for every row,
    /// laid over the input.
    fn compute(&self, input: &Arc<Node>, context: &Context) -> Result<Effect> {
        if !self.checks_every_row() {
            return Err(invalid!(ComputeFirst));
        }
        let positions = read_positions(self, input)?;
        let read = Arc::new(input.schema().project(&positions)?);
        let schema = Arc::new(Schema::new_with_metadata(
            self.fields(&read)?,
            read.metadata().clone(),
        ));
        let progress = context.progress.as_ref().map(|p| (p, Task::Computing));
        let mut batches = Vec::new();
        for piece in input.read_parallel(Some(positions), progress, |b, first| Ok((b, first))) {
            let (pieces, mut first_row) = piece?;
            for batch in pieces {
                let rows = batch.num_rows();
                let out = self.apply_from(input, &batch, &schema, first_row)?;
                let options = RecordBatchOptions::new().with_row_count(Some(rows));
                batches.push(RecordBatch::try_new_with_options(
                    schema.clone(),
                    out.columns().to_vec(),
                    &options,
                )?);
                first_row += rows;
            }
        }
        Ok(Effect::Patch(Table::new(schema, batches)?))
    }

    fn derive(&self, input: &Arc<Node>, rows: Range<usize>) -> Result<Vec<ArrayRef>> {
        let positions = read_positions(self, input)?;
        let first_row = rows.start;
        let batch = input.read(rows, &positions)?;
        let schema = Arc::new(Schema::new_with_metadata(
            self.fields(&batch.schema())?,
            batch.schema().metadata().clone(),
        ));
        Ok(self
            .apply_from(input, &batch, &schema, first_row)?
            .columns()
            .to_vec())
    }
}

/// Where the columns `op` reads are in `input`, in the input's order (as
/// when planned).
fn read_positions(op: &impl ColumnOp, input: &Arc<Node>) -> Result<Vec<usize>> {
    let mut positions = op
        .reads(input.schema())
        .iter()
        .map(|name| input.schema().index_of(name))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    positions.sort_unstable();
    Ok(positions)
}

/// The columns of `schema` named in `reads`, in their order there.
fn read_schema(schema: &Schema, reads: &[String]) -> Result<Schema> {
    let positions: Vec<usize> = schema
        .fields()
        .iter()
        .enumerate()
        .filter(|(_, f)| reads.contains(f.name()))
        .map(|(i, _)| i)
        .collect();
    if let Some(missing) = reads.iter().find(|r| schema.index_of(r).is_err()) {
        return Err(invalid!(ColumnNotFound, column = missing));
    }
    Ok(schema.project(&positions)?)
}
