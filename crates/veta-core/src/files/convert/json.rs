//! JSON import: one object per line, or an array of objects.

use serde_json::value::RawValue;

use super::guess::Seen;
use super::*;

// JSON.

pub(super) fn json_input<'a>(
    path: &Path,
    progress: Option<&'a mut dyn FnMut(f32) -> bool>,
) -> Result<(Box<dyn Read + 'a>, bool)> {
    let mut probe = BufReader::new(File::open(path)?);
    let array = probe
        .fill_buf()?
        .iter()
        .find(|b| !b.is_ascii_whitespace() && ![0xEF, 0xBB, 0xBF].contains(*b))
        == Some(&b'[');
    let input = Input::open(path, TextEncoding::Utf8, progress)?;
    Ok(if array {
        (Box::new(ArrayToLines::new(input)), true)
    } else {
        (Box::new(input), false)
    })
}

/// Column names and types guessed from all of a JSON file's objects (so
/// keys that first appear late aren't dropped), in the order keys first
/// appear. This reads the file twice more than the import itself.
pub(super) fn json_schema(path: &Path) -> Result<SchemaRef> {
    let (input, _) = json_input(path, None)?;
    let (schema, _) = arrow::json::reader::infer_json_schema(BufReader::new(input), None)?;
    let (input, _) = json_input(path, None)?;
    let seen = seen(BufReader::new(input));
    let mut fields: Vec<_> = schema
        .fields()
        .iter()
        .map(|f| seen.refine_field(f))
        .collect();
    fields.sort_by_key(|f| {
        seen.fields
            .iter()
            .position(|(k, _)| k == f.name())
            .unwrap_or(usize::MAX)
    });
    Ok(Arc::new(Schema::new(fields)))
}

/// What the file's objects hold, key by key.
fn seen(input: impl Read) -> Seen {
    let mut seen = Seen::default();
    let rows = serde_json::Deserializer::from_reader(input).into_iter::<Box<RawValue>>();
    for row in rows {
        // The import itself reports a mistake in the file.
        if row.and_then(|row| seen.add(&row)).is_err() {
            break;
        }
    }
    seen
}

/// The first `rows` rows of a JSON file.
pub fn preview_json(path: &Path, rows: usize) -> Result<RecordBatch> {
    let schema = json_schema(path)?;
    let (input, _) = json_input(path, None)?;
    let mut reader = arrow::json::ReaderBuilder::new(schema.clone())
        .with_batch_size(rows.max(1))
        .build(BufReader::new(input))?;
    match reader.next() {
        Some(batch) => Ok(batch?),
        None => Ok(RecordBatch::new_empty(schema)),
    }
}

/// Reads a JSON file into memory, or into a paged temporary file when it
/// comes to more than `memory_budget` bytes.
pub(crate) fn read_json_data(
    path: &Path,
    memory_budget: usize,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Arc<dyn DataSource>> {
    let schema = json_schema(path)?;
    let mut cancelled_flag = false;
    let source = {
        let mut progress = |f: f32| {
            let go = progress(f);
            if !go {
                cancelled_flag = true;
            }
            go
        };
        let (input, _) = json_input(path, Some(&mut progress))?;
        let reader = arrow::json::ReaderBuilder::new(schema.clone())
            .with_batch_size(BATCH_ROWS)
            .build(BufReader::new(input))?;
        store(
            &schema,
            reader.map(|b| b.map_err(Error::from)),
            memory_budget,
        )
    };
    cancelled(source, cancelled_flag)
}
