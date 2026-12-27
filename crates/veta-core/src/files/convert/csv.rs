//! CSV import: the values as text, and the types they seem to have, for
//! front ends that offer them (#374).

use std::collections::HashSet;

use super::guess::offset_type;
use super::*;
use arrow::array::AsArray;
use arrow::datatypes::TimeUnit;

// CSV.

pub(super) fn csv_format(options: &CsvOptions) -> arrow::csv::reader::Format {
    arrow::csv::reader::Format::default()
        .with_header(options.header)
        .with_delimiter(options.delimiter)
        // No quoting: a byte that doesn't occur in text files.
        .with_quote(options.quote.unwrap_or(0))
        .with_truncated_rows(true)
}

pub(super) fn array_text(array: &ArrayRef, row: usize) -> String {
    array
        .as_any()
        .downcast_ref::<StringArray>()
        .filter(|a| a.is_valid(row))
        .map(|a| a.value(row).to_owned())
        .unwrap_or_default()
}

/// Most text read to guess types or preview rows: with a quote that is never
/// closed, the first record would run to the end of the file (#160).
const SAMPLE_BYTES: u64 = 256 * 1024 * 1024;

/// The file's columns, all text: named by its header, or `column_1`,
/// `column_2`, … without one. A name given again gets a number (`id_2`), as
/// steps find columns by name.
fn csv_schema(path: &Path, options: &CsvOptions) -> Result<SchemaRef> {
    let input = Input::open(path, options.encoding, None)?.take(SAMPLE_BYTES);
    let (schema, _) = csv_format(options).infer_schema(input, Some(0))?;
    let given: HashSet<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    let mut used = HashSet::new();
    let mut fields = Vec::with_capacity(schema.fields().len());
    for field in schema.fields() {
        let free = |name: &String| !used.contains(name) && !given.contains(name.as_str());
        let name = match used.contains(field.name()) {
            false => field.name().clone(),
            true => (2..)
                .map(|n| format!("{}_{n}", field.name()))
                .find(free)
                .unwrap_or_default(),
        };
        used.insert(name.clone());
        fields.push(Field::new(name, DataType::Utf8, true));
    }
    Ok(Arc::new(Schema::new(fields)))
}

/// The type each column of a CSV file seems to have, from its first
/// [`INFER_ROWS`] rows, with numbers and dates written as `read` says. A
/// guess, to offer to a person: reading the file never uses it.
pub fn guess_csv_types(
    path: &Path,
    options: &CsvOptions,
    read: &CastOptions,
) -> Result<Vec<DataType>> {
    let input = Input::open(path, options.encoding, None)?.take(SAMPLE_BYTES);
    let (schema, _) = csv_format(options).infer_schema(input, Some(INFER_ROWS))?;
    let mut fields: Vec<Field> = schema
        .fields()
        .iter()
        .map(|f| match f.data_type() {
            // A column with no values at all (or a file with only its
            // header) is text, as in other tools, not Arrow's null (#330).
            DataType::Null => Field::new(f.name(), DataType::Utf8, true),
            // Later times may have more digits than the first rows', which
            // would be cut (#379).
            DataType::Timestamp(TimeUnit::Second | TimeUnit::Millisecond, zone) => {
                let to = DataType::Timestamp(TimeUnit::Microsecond, zone.clone());
                Field::new(f.name(), to, true)
            }
            t => Field::new(f.name(), t.clone(), true),
        })
        .collect();
    // Arrow keeps a column as text when one value doesn't fit, and reads
    // neither decimal commas, thousands separators nor dates in another
    // format than ISO: check the sample ourselves (#302).
    let mut guesses = vec![(DataType::Int64, None), (DataType::Float64, None)];
    if let Some(format) = &read.format {
        guesses.push((date_type(format), Some(format.clone())));
    }
    let check = |t: &DataType| matches!(t, DataType::Utf8 | DataType::Timestamp(..));
    if fields.iter().any(|f| check(f.data_type())) {
        let sample = preview_csv(path, options, INFER_ROWS)?;
        for (i, field) in fields.iter_mut().enumerate() {
            let column = sample.column(i);
            // Arrow reads times with an offset without saying they are in
            // UTC (#371).
            let texts = column.as_string::<i32>().iter().flatten();
            if let Some(to) = offset_type(field.data_type(), texts) {
                *field = Field::new(field.name(), to, true);
                continue;
            }
            if field.data_type() != &DataType::Utf8 || column.len() == column.null_count() {
                continue;
            }
            // The type most values fit; the first of a tie.
            let values = column.len() - column.null_count();
            let mut best: Option<(&DataType, usize)> = None;
            for (to, format) in &guesses {
                let cast = Cast {
                    column: field.name().clone(),
                    to: to.clone(),
                    options: CastOptions {
                        decimal: read.decimal,
                        thousands: read.thousands,
                        format: format.clone(),
                        ..CastOptions::default()
                    },
                };
                let preview = cast.preview(column);
                if mostly_fit(&preview, values) && best.is_none_or(|(_, f)| preview.failed < f) {
                    best = Some((to, preview.failed));
                }
            }
            if let Some((to, _)) = best {
                // Whole numbers too large for int64: a float would drop
                // digits (#325).
                let large = (to == &DataType::Float64).then(|| {
                    let mut wholes = super::guess::Wholes::default();
                    for row in (0..column.len()).filter(|&row| column.is_valid(row)) {
                        wholes.add(array_text(column, row).trim());
                    }
                    wholes.large_type()
                });
                let to = large.flatten().unwrap_or_else(|| to.clone());
                *field = Field::new(field.name(), to, true);
            }
        }
    }
    Ok(fields.iter().map(|f| f.data_type().clone()).collect())
}

/// Whether a type fits a column: at least three in four of its `values`
/// (not empty) convert.
fn mostly_fit(preview: &crate::transforms::cast::CastPreview, values: usize) -> bool {
    values > 0 && preview.failed < values && preview.failed * 4 <= values
}

/// The type of values written with date `format`: a timestamp when it
/// has a time of day, else a date.
fn date_type(format: &str) -> DataType {
    let time = ["%H", "%I", "%M", "%S", "%T", "%R", "%f", "%p", "%s"];
    match time.iter().any(|code| format.contains(code)) {
        true => DataType::Timestamp(TimeUnit::Microsecond, None),
        false => DataType::Date32,
    }
}

/// The first `rows` rows of a CSV file, all text.
pub fn preview_csv(path: &Path, options: &CsvOptions, rows: usize) -> Result<RecordBatch> {
    let schema = csv_schema(path, options)?;
    let input = Input::open(path, options.encoding, None)?.take(SAMPLE_BYTES);
    let mut reader = arrow::csv::ReaderBuilder::new(schema.clone())
        .with_format(csv_format(options))
        .with_batch_size(rows.max(1))
        .build(input)?;
    match reader.next() {
        Some(batch) => Ok(batch?),
        None => Ok(RecordBatch::new_empty(schema)),
    }
}

/// Hands a CSV file's columns and its batches, parsed and converted as
/// `casts` say on all cores, to `write`.
fn read_batches<T>(
    path: &Path,
    options: &CsvOptions,
    casts: &[Cast],
    progress: &mut dyn FnMut(f32) -> bool,
    write: impl FnOnce(&SchemaRef, &mut dyn Iterator<Item = Result<RecordBatch>>) -> Result<T>,
) -> Result<T> {
    let schema = csv_schema(path, options)?;
    let typed: SchemaRef = Arc::new(Schema::new(cast_fields(casts, &schema)?));
    let mut input = Input::open(path, options.encoding, Some(progress))?;
    let written = {
        let mut reader = super::chunks::ParallelCsv::new(
            &mut input,
            schema.clone(),
            casts,
            csv_format(options),
            options.header,
            options.quote,
            BATCH_ROWS,
        );
        write(&typed, &mut reader)
    };
    cancelled(written, input.cancelled)
}

/// Reads a CSV file, all text, into memory, or into a paged temporary file
/// when it comes to more than `memory_budget` bytes.
pub(crate) fn read_csv_data(
    path: &Path,
    options: &CsvOptions,
    memory_budget: usize,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Arc<dyn DataSource>> {
    read_batches(path, options, &[], progress, |schema, batches| {
        store(schema, batches, memory_budget)
    })
}

/// Converts a CSV file straight into a new Parquet file at `target`, its
/// columns text but for those `casts` give a type: as reading it, casting
/// and saving would, without the copy of the text in between (#376: half
/// the time and memory).
pub fn convert_csv(path: &Path, options: &CsvOptions, casts: &[Cast], target: &Path) -> Result<()> {
    read_batches(path, options, casts, &mut |_| true, |schema, batches| {
        crate::files::parquet::write_new_file(schema, batches, target)
    })
}
