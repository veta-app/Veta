//! Reading a CSV file.

use std::path::PathBuf;

use super::reading;
use std::sync::Arc;

use crate::error::Result;
use crate::files::convert::{CsvOptions, read_csv_data};
use crate::plan::{Context, Effect, FileSettings, Node, Planned, Step};
use crate::recipe::Op;

/// Reads a CSV file, every column as text (#374). CSV can't be read in
/// parts, so it is read when the step is added, lazy or not.
#[derive(Debug)]
pub(crate) struct ReadCsv {
    pub(crate) path: PathBuf,
    pub(crate) options: CsvOptions,
}

impl Step for ReadCsv {
    fn op(&self) -> Result<Op> {
        Ok(Op::ReadCsv {
            path: self.path.clone(),
            options: self.options.clone(),
        })
    }

    fn plan(&self, _input: &Arc<Node>, context: &Context) -> Result<Planned> {
        // Half the budget: the columns converted from it take the rest.
        let budget = crate::memory::budget() / 2;
        let mut progress = reading(context);
        let data = read_csv_data(&self.path, &self.options, budget, &mut progress)?;
        Ok(Planned {
            schema: data.schema(),
            effect: Effect::Data(data),
            file: Some(FileSettings::default()),
        })
    }
}
