//! [`HashParts`]: the 64-bit hashes of a column's values, to count the
//! distinct ones exactly. They are split into parts by their top bits, so
//! each part is counted on its own, on all cores; a part's hashes move to a
//! stored table a piece at a time, which goes to disk past the memory
//! budget (#359), as the numbers for quartiles do (decision 105).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arrow::array::{AsArray, UInt64Array};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef, UInt64Type};
use arrow::record_batch::RecordBatch;

use crate::error::Result;
use crate::plan::store::Spool;

/// Parts the hashes are split into, by their top bits: a value can be in
/// several pieces of a column, and appending the pieces' hashes to parts,
/// then sorting each part on its own on all cores, counts them faster than
/// putting them into one set.
const PARTS: usize = 64;

fn schema() -> SchemaRef {
    Arc::new(Schema::new(vec![Field::new("h", DataType::UInt64, false)]))
}

/// Hashes split into [`PARTS`] parts.
#[derive(Debug)]
pub(crate) struct HashParts {
    memory: Vec<Vec<u64>>,
    stored: Vec<Option<Spool>>,
}

impl Default for HashParts {
    fn default() -> Self {
        Self {
            memory: vec![Vec::new(); PARTS],
            stored: vec![None; PARTS],
        }
    }
}

impl HashParts {
    /// Adds `hashes` to their parts.
    pub(crate) fn extend(&mut self, hashes: impl IntoIterator<Item = u64>) -> Result<()> {
        // A part's hashes are stored once they fill a share of a chunk, so
        // all parts together hold about one chunk in memory.
        let piece = (crate::memory::chunk_bytes() / PARTS / size_of::<u64>()).max(1024);
        for hash in hashes {
            let part = (hash >> (64 - PARTS.trailing_zeros())) as usize;
            self.memory[part].push(hash);
            if self.memory[part].len() >= piece {
                self.store(part)?;
            }
        }
        Ok(())
    }

    /// Moves part `part`'s hashes in memory to its stored table.
    fn store(&mut self, part: usize) -> Result<()> {
        let hashes = std::mem::take(&mut self.memory[part]);
        let batch = RecordBatch::try_new(schema(), vec![Arc::new(UInt64Array::from(hashes))])?;
        let stored = self.stored[part].get_or_insert_with(|| Spool::new(schema()));
        stored.push(batch)?;
        stored.store()
    }

    /// Adds `other`'s hashes.
    pub(crate) fn append(&mut self, other: HashParts) -> Result<()> {
        for (part, (memory, stored)) in other.memory.into_iter().zip(other.stored).enumerate() {
            if let Some(theirs) = stored {
                match &mut self.stored[part] {
                    Some(mine) => mine.append(theirs)?,
                    None => self.stored[part] = Some(theirs),
                }
            }
            self.extend(memory)?;
        }
        Ok(())
    }

    /// The number of distinct hashes, each part read back and sorted on its
    /// own, on all cores.
    pub(crate) fn count(self) -> Result<u64> {
        let mut parts: Vec<(Vec<u64>, Option<Spool>)> =
            self.memory.into_iter().zip(self.stored).collect();
        let chunk = PARTS.div_ceil(crate::parallel::threads().max(1));
        let total = AtomicU64::new(0);
        std::thread::scope(|scope| {
            let handles: Vec<_> = parts
                .chunks_mut(chunk)
                .map(|group| {
                    let total = &total;
                    scope.spawn(move || -> Result<()> {
                        for (memory, stored) in group {
                            let mut part = std::mem::take(memory);
                            if let Some(stored) = stored.take() {
                                let all = stored.read(0..stored.num_rows())?;
                                part.extend_from_slice(
                                    all.column(0).as_primitive::<UInt64Type>().values(),
                                );
                            }
                            part.sort_unstable();
                            part.dedup();
                            total.fetch_add(part.len() as u64, Ordering::Relaxed);
                        }
                        Ok(())
                    })
                })
                .collect();
            handles
                .into_iter()
                .try_for_each(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
        })?;
        Ok(total.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_distinct_hashes_also_when_stored() {
        // Small chunks: 1024 hashes a part go to a table.
        let _limits = crate::memory::TestLimits::new(Some((1 << 20, 64 * 1024)));
        let hashes = |n: u64| (0..n).map(|i| i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut parts = HashParts::default();
        parts.extend(hashes(300_000)).unwrap();
        parts.extend(hashes(1000)).unwrap();
        let mut other = HashParts::default();
        other.extend(hashes(400_000)).unwrap();
        parts.append(other).unwrap();
        assert!(
            parts.stored.iter().any(Option::is_some),
            "some went to a table"
        );
        assert_eq!(parts.count().unwrap(), 400_000);
    }
}
