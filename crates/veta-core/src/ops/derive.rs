//! Column operations: steps that make new columns from some input columns,
//! row for row. Each answers which columns it reads, what comes out of a
//! schema and of a batch; the rest (keeping the new columns, deriving them
//! as read while lazy, passing the other columns through) is shared.

use std::collections::{HashMap, HashSet};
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
pub(crate) trait ColumnOp: fmt::Debug + Send + Sync + Sized {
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
    /// rows.
    fn checks_every_row(&self) -> bool {
        false
    }

    /// The operation making only the columns `wanted` (names of its output
    /// fields), when it can leave the others out: reading one column then
    /// doesn't make them all.
    fn only(&self, _wanted: &[&str]) -> Option<Self> {
        None
    }
}

/// Where the output's columns come from: those `op` reads are new ones, in
/// the order of its fields of them.
fn column_map(op: &impl ColumnOp, schema: &Schema, output: &[Field]) -> Result<Vec<Col>> {
    let reads: HashSet<String> = op.reads(schema).into_iter().collect();
    let made = op.fields(&read_schema(schema, &reads)?)?;
    let made: HashMap<&str, usize> = names(&made).zip(0..).collect();
    let input: HashMap<&str, usize> = schema
        .fields()
        .iter()
        .map(|f| f.name().as_str())
        .zip(0..)
        .collect();
    names(output)
        .map(|name| match input.get(name) {
            Some(&i) if !reads.contains(name) => Ok(Col::Input(i)),
            _ => match made.get(name) {
                Some(&n) => Ok(Col::New(n)),
                None => Err(invalid!(ColumnNotFound, column = name)),
            },
        })
        .collect()
}

fn names(fields: &[Field]) -> impl Iterator<Item = &str> {
    fields.iter().map(|f| f.name().as_str())
}

impl<T: ColumnOp + 'static> Step for T {
    fn op(&self) -> Result<Op> {
        ColumnOp::op(self)
    }

    fn plan(&self, input: &Arc<Node>, _context: &Context) -> Result<Planned> {
        let schema = input.schema();
        let fields = self.fields(schema)?;
        let map = column_map(self, schema, &fields)?;
        let output = Schema::new_with_metadata(fields, schema.metadata().clone());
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
    /// kept if they fit in memory. If they don't, every row has been
    /// checked, and the columns are made again as they are read.
    fn compute(self: Arc<Self>, input: &Arc<Node>, context: &Context) -> Result<Effect> {
        if !self.checks_every_row() {
            return Err(invalid!(ComputeFirst));
        }
        let map = column_map(&*self, input.schema(), &self.fields(input.schema())?)?;
        let positions = read_positions(&*self, input)?;
        let read = input.schema().project(&positions)?;
        let schema = Arc::new(Schema::new_with_metadata(
            self.fields(&read)?,
            read.metadata().clone(),
        ));
        let progress = context.progress.as_ref().map(|p| (p, Task::Computing));
        let (op, from, made) = (self, input.clone(), schema.clone());
        let pieces = input.read_parallel(Some(positions), progress, move |batches, first| {
            let mut first_row = first;
            batches
                .iter()
                .map(|batch| {
                    let rows = batch.num_rows();
                    let out = op.apply_from(&from, batch, &made, first_row)?;
                    first_row += rows;
                    let options = RecordBatchOptions::new().with_row_count(Some(rows));
                    Ok(RecordBatch::try_new_with_options(
                        made.clone(),
                        out.columns().to_vec(),
                        &options,
                    )?)
                })
                .collect::<Result<Vec<_>>>()
        });
        let budget = crate::memory::budget();
        let (mut kept, mut bytes) = (Vec::new(), 0);
        for batches in pieces {
            let batches = batches?;
            let size = batches.iter().map(RecordBatch::get_array_memory_size);
            bytes += size.sum::<usize>();
            match bytes <= budget {
                true => kept.extend(batches),
                false => kept = Vec::new(),
            }
        }
        match bytes <= budget {
            true => Ok(Effect::Patch(map, Table::new(schema, kept)?)),
            false => Ok(Effect::Derived(map)),
        }
    }

    fn derive(
        &self,
        input: &Arc<Node>,
        rows: Range<usize>,
        wanted: &[usize],
    ) -> Result<Vec<ArrayRef>> {
        let reads = self.reads(input.schema()).into_iter().collect();
        let made = self.fields(&read_schema(input.schema(), &reads)?)?;
        let wanted: Vec<&str> = wanted.iter().map(|&n| made[n].name().as_str()).collect();
        let part = match wanted.len() < made.len() {
            true => self.only(&wanted),
            false => None,
        };
        let op = part.as_ref().unwrap_or(self);
        let positions = read_positions(op, input)?;
        let first_row = rows.start;
        let batch = input.read(rows, &positions)?;
        let schema = Arc::new(Schema::new_with_metadata(
            op.fields(&batch.schema())?,
            batch.schema().metadata().clone(),
        ));
        let out = op.apply_from(input, &batch, &schema, first_row)?;
        wanted
            .iter()
            .map(|name| {
                out.column_by_name(name)
                    .cloned()
                    .ok_or_else(|| invalid!(ColumnNotFound, column = name))
            })
            .collect()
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
fn read_schema(schema: &Schema, reads: &HashSet<String>) -> Result<Schema> {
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
