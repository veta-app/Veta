//! Reading and writing Parquet files.

use crate::error::invalid;
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use parquet::arrow::ArrowSchemaConverter;
use parquet::arrow::arrow_reader::{ArrowReaderMetadata, ArrowReaderOptions};
use parquet::basic::{
    BrotliLevel, Compression as PqCompression, Encoding as PqEncoding, GzipLevel, Type as Physical,
    ZstdLevel,
};
use parquet::file::metadata::{ColumnChunkMetaData, KeyValue as PqKeyValue, ParquetMetaData};
use parquet::file::properties::{EnabledStatistics, WriterProperties, WriterVersion};
use parquet::schema::types::Type as ParquetType;

use arrow::datatypes::{DataType, Field, FieldRef, Fields, Schema, SchemaRef, TimeUnit};
use arrow::record_batch::RecordBatch;

use crate::error::Result;
use crate::files::replace::Replacement;
pub use crate::files::temp::remove_stale_temp_files;
use crate::model::{
    ColumnSettings, Compression, Encoding, FileInfo, FileMetadata, FormatVersion, KeyValue,
    RowGroupInfo, StatisticsLevel, WriterSettings,
};

/// Refuses footers whose row counts can't be right (#157): negative, fewer
/// values in a column than rows, or a total too large to count. Row groups
/// are trusted to that extent; data that doesn't match fails when read.
pub(crate) fn check_row_counts(metadata: &ParquetMetaData) -> Result<()> {
    let mut total: usize = 0;
    for (row_group, rg) in metadata.row_groups().iter().enumerate() {
        let wrong = || invalid!(FileRowCounts, row_group = row_group);
        let rows = usize::try_from(rg.num_rows()).map_err(|_| wrong())?;
        if rg.columns().iter().any(|c| c.num_values() < rg.num_rows()) {
            return Err(wrong());
        }
        total = total.checked_add(rows).ok_or_else(wrong)?;
    }
    Ok(())
}

/// The file's schema with INT96 timestamps (Spark, Hive, Impala) read as
/// microseconds, not nanoseconds: saved back as INT64 microseconds, which
/// those tools read, and dates outside 1677–2262 fit (#357, decision 125).
pub(crate) fn int96_as_micros(
    metadata: ArrowReaderMetadata,
    options: ArrowReaderOptions,
) -> Result<ArrowReaderMetadata> {
    let mut changed = false;
    let fields: Fields = metadata
        .schema()
        .fields()
        .iter()
        .zip(metadata.parquet_schema().root_schema().get_fields())
        .map(|(field, column)| int96_hint(field, column, &mut changed))
        .collect();
    if !changed {
        return Ok(metadata);
    }
    let schema = Schema::new_with_metadata(fields, metadata.schema().metadata().clone());
    let footer = metadata.metadata().clone();
    Ok(ArrowReaderMetadata::try_new(
        footer,
        options.with_schema(Arc::new(schema)),
    )?)
}

/// `field` as [`int96_as_micros`] reads it, `column` its Parquet type
/// (structs are followed; INT96 in lists stays nanoseconds).
fn int96_hint(field: &FieldRef, column: &ParquetType, changed: &mut bool) -> FieldRef {
    match field.data_type() {
        DataType::Timestamp(TimeUnit::Nanosecond, zone)
            if column.is_primitive() && column.get_physical_type() == Physical::INT96 =>
        {
            *changed = true;
            let micros = DataType::Timestamp(TimeUnit::Microsecond, zone.clone());
            Arc::new(field.as_ref().clone().with_data_type(micros))
        }
        DataType::Struct(children)
            if column.is_group() && column.get_fields().len() == children.len() =>
        {
            let children: Fields = children
                .iter()
                .zip(column.get_fields())
                .map(|(field, column)| int96_hint(field, column, changed))
                .collect();
            Arc::new(
                field
                    .as_ref()
                    .clone()
                    .with_data_type(DataType::Struct(children)),
            )
        }
        _ => field.clone(),
    }
}

pub(crate) fn file_info(metadata: &ParquetMetaData, file_size: u64) -> FileInfo {
    FileInfo {
        file_size,
        row_groups: metadata
            .row_groups()
            .iter()
            .map(|rg| RowGroupInfo {
                num_rows: usize::try_from(rg.num_rows()).unwrap_or(0),
                compressed_size: u64::try_from(rg.compressed_size()).unwrap_or(0),
                uncompressed_size: u64::try_from(rg.total_byte_size()).unwrap_or(0),
            })
            .collect(),
    }
}

pub(crate) fn file_metadata(metadata: &ParquetMetaData) -> FileMetadata {
    let fm = metadata.file_metadata();
    FileMetadata {
        key_value: fm
            .key_value_metadata()
            .map(|kvs| {
                kvs.iter()
                    .map(|kv| KeyValue {
                        key: kv.key.clone(),
                        value: kv.value.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        created_by: fm.created_by().map(str::to_owned),
        columns: Vec::new(),
    }
}

/// Recovers writer settings from the file's metadata.
///
/// Column settings come from the first row group (writers use the same
/// settings for every row group). The row-group size is the largest row
/// group's row count. Things Parquet does not record (compression levels,
/// page size limits) are left at their defaults.
pub(crate) fn writer_settings(metadata: &ParquetMetaData) -> WriterSettings {
    let defaults = WriterSettings::default();
    let format_version = if metadata.file_metadata().version() >= 2 {
        FormatVersion::V2
    } else {
        FormatVersion::V1
    };
    let max_row_group_rows = metadata
        .row_groups()
        .iter()
        .filter_map(|rg| usize::try_from(rg.num_rows()).ok())
        .max()
        .filter(|&n| n > 0)
        .unwrap_or(defaults.max_row_group_rows);
    let columns = metadata
        .row_groups()
        .first()
        .map(|rg| {
            rg.columns()
                .iter()
                .map(|c| (c.column_path().string(), column_settings(c)))
                .collect()
        })
        .unwrap_or_default();

    WriterSettings {
        format_version,
        max_row_group_rows,
        // New columns follow the file's first column, except for its
        // encoding, which may only suit that column's type.
        default_column: metadata
            .row_groups()
            .first()
            .and_then(|rg| rg.columns().first())
            .map(|c| ColumnSettings {
                encoding: Encoding::Plain,
                ..column_settings(c)
            })
            .unwrap_or(defaults.default_column),
        columns,
    }
}

fn column_settings(column: &ColumnChunkMetaData) -> ColumnSettings {
    let encodings: Vec<PqEncoding> = column.encodings().collect();
    #[allow(deprecated)] // PLAIN_DICTIONARY is deprecated but still found in old files.
    let dictionary = column.dictionary_page_offset().is_some()
        || encodings
            .iter()
            .any(|e| matches!(e, PqEncoding::RLE_DICTIONARY | PqEncoding::PLAIN_DICTIONARY));

    // RLE is listed for definition/repetition levels and PLAIN for dictionary
    // pages, so a specialised encoding, if present, is the data encoding.
    // With a dictionary, the fallback encoding only appears if the dictionary
    // overflowed, so it can't always be recovered.
    let encoding = encodings
        .iter()
        .find_map(|e| match e {
            PqEncoding::DELTA_BINARY_PACKED => Some(Encoding::DeltaBinaryPacked),
            PqEncoding::DELTA_LENGTH_BYTE_ARRAY => Some(Encoding::DeltaLengthByteArray),
            PqEncoding::DELTA_BYTE_ARRAY => Some(Encoding::DeltaByteArray),
            PqEncoding::BYTE_STREAM_SPLIT => Some(Encoding::ByteStreamSplit),
            _ => None,
        })
        .unwrap_or(Encoding::Plain);

    let statistics = if column.column_index_offset().is_some() {
        StatisticsLevel::Page
    } else if column.statistics().is_some() {
        StatisticsLevel::Chunk
    } else {
        StatisticsLevel::None
    };

    ColumnSettings {
        compression: compression(column.compression()),
        encoding,
        dictionary,
        statistics,
        bloom_filter: column.bloom_filter_offset().is_some(),
    }
}

fn compression(c: PqCompression) -> Compression {
    match c {
        PqCompression::UNCOMPRESSED => Compression::Uncompressed,
        PqCompression::SNAPPY => Compression::Snappy,
        PqCompression::GZIP(_) => Compression::Gzip(None),
        PqCompression::LZO => Compression::Lzo,
        PqCompression::BROTLI(_) => Compression::Brotli(None),
        PqCompression::LZ4 => Compression::Lz4,
        PqCompression::ZSTD(_) => Compression::Zstd(None),
        PqCompression::LZ4_RAW => Compression::Lz4Raw,
    }
}

/// Key written by Arrow writers with the serialized Arrow schema. The writer
/// regenerates it, so the document's copy is never written back.
pub const ARROW_SCHEMA_KEY: &str = "ARROW:schema";

/// Writes `batches` to a new Parquet file at `target`, with the settings
/// of a new document, through a temporary file renamed into place.
pub(crate) fn write_new_file(
    schema: &SchemaRef,
    batches: impl Iterator<Item = Result<RecordBatch>>,
    target: &Path,
) -> Result<()> {
    let (replacement, file) = Replacement::create(target)?;
    write_batches(
        schema,
        batches,
        &FileMetadata::default(),
        &WriterSettings::default(),
        file,
    )?;
    replacement.commit()
}

/// Writes `batches` (with the columns of `schema`) into `file` as Parquet.
/// The next batch is produced while the last one is encoded.
pub(crate) fn write_batches(
    schema: &SchemaRef,
    batches: impl Iterator<Item = Result<RecordBatch>>,
    metadata: &FileMetadata,
    settings: &WriterSettings,
    file: File,
) -> Result<()> {
    let schema = with_metadata(schema, metadata);
    let props = writer_properties(&schema, metadata, settings)?;
    let mut writer = crate::files::writer::ParallelWriter::new(file, schema.clone(), props)?;
    let mut batches = batches;
    while let Some(batch) = crate::profile::time("save: waiting for rows", || batches.next()) {
        let batch = batch?;
        let batch = RecordBatch::try_new_with_options(
            schema.clone(),
            batch.columns().to_vec(),
            &arrow::record_batch::RecordBatchOptions::new().with_row_count(Some(batch.num_rows())),
        )?;
        crate::profile::time("save: handing rows to the encoders", || {
            writer.write(&batch)
        })?;
    }
    crate::profile::time("save: finishing the file", || writer.close())?;
    Ok(())
}

/// `schema` with the file's key/value metadata as its own, and the column
/// metadata edited in Veta in place of the columns' own. The writer embeds
/// the schema (`ARROW:schema`), whose metadata Arrow readers (pyarrow,
/// polars, DuckDB) show; it must match the file's (#309).
fn with_metadata(schema: &SchemaRef, metadata: &FileMetadata) -> SchemaRef {
    let own: HashMap<String, String> = metadata
        .key_value
        .iter()
        .filter(|kv| kv.key != ARROW_SCHEMA_KEY)
        .map(|kv| (kv.key.clone(), kv.value.clone().unwrap_or_default()))
        .collect();
    if metadata.columns.is_empty() {
        return Arc::new(schema.as_ref().clone().with_metadata(own));
    }
    let fields: Vec<Field> = schema
        .fields()
        .iter()
        .map(|field| match metadata.column(field.name()) {
            Some(entries) => field.as_ref().clone().with_metadata(
                entries
                    .iter()
                    .map(|kv| (kv.key.clone(), kv.value.clone().unwrap_or_default()))
                    .collect::<HashMap<_, _>>(),
            ),
            None => field.as_ref().clone(),
        })
        .collect();
    Arc::new(Schema::new_with_metadata(fields, own))
}

/// A leaf column, as the writer settings name it.
#[derive(Debug, Clone, PartialEq)]
pub struct LeafColumn {
    /// The dotted path Parquet stores (`point.x`, `tags.list.element`): the
    /// key of [`WriterSettings::columns`].
    pub path: String,
    /// The name shown to users, as recipes write paths (`point.x`,
    /// `tags[]`, `counts{}.key`, `orders[].qty`).
    pub name: String,
    /// The top-level column it belongs to.
    pub column: String,
    pub data_type: DataType,
}

/// The leaf columns of `schema`, in the order Parquet stores them.
pub fn leaf_columns(schema: &Schema) -> Result<Vec<LeafColumn>> {
    fn leaves(data_type: &DataType, out: &mut Vec<DataType>) {
        match data_type {
            DataType::Struct(fields) => {
                for f in fields {
                    leaves(f.data_type(), out);
                }
            }
            DataType::List(f)
            | DataType::LargeList(f)
            | DataType::FixedSizeList(f, _)
            | DataType::ListView(f)
            | DataType::LargeListView(f)
            | DataType::Map(f, _) => leaves(f.data_type(), out),
            DataType::Dictionary(_, value) => leaves(value, out),
            other => out.push(other.clone()),
        }
    }
    let descriptor = ArrowSchemaConverter::new().convert(schema)?;
    let mut types = Vec::new();
    for field in schema.fields() {
        leaves(field.data_type(), &mut types);
    }
    if descriptor.columns().len() != types.len() {
        return Err(invalid!(UnexpectedNestedSchema));
    }
    descriptor
        .columns()
        .iter()
        .zip(types)
        .map(|(leaf, data_type)| {
            let parts = leaf.path().parts();
            let field = parts
                .first()
                .and_then(|name| schema.field_with_name(name).ok())
                .ok_or_else(|| invalid!(UnexpectedNestedSchema))?;
            Ok(LeafColumn {
                path: leaf.path().string(),
                name: format!(
                    "{}{}",
                    field.name(),
                    leaf_name(field.data_type(), &parts[1..])
                ),
                column: field.name().clone(),
                data_type,
            })
        })
        .collect()
}

/// The rest of a leaf's shown name, from the Parquet path below a value of
/// `data_type`: `.field` for struct fields, `[]` for list items (Parquet's
/// `list.element`), `{}.key` or `{}.value` for map entries.
fn leaf_name(data_type: &DataType, parts: &[String]) -> String {
    match data_type {
        DataType::Struct(fields) => match parts.split_first() {
            Some((name, rest)) => match fields.iter().find(|f| f.name() == name) {
                Some(f) => format!(".{name}{}", leaf_name(f.data_type(), rest)),
                None => format!(".{}", parts.join(".")),
            },
            None => String::new(),
        },
        DataType::List(item)
        | DataType::LargeList(item)
        | DataType::FixedSizeList(item, _)
        | DataType::ListView(item)
        | DataType::LargeListView(item) => {
            format!(
                "[]{}",
                leaf_name(item.data_type(), parts.get(2..).unwrap_or(&[]))
            )
        }
        DataType::Map(entries, _) => {
            let rest = parts.get(1..).unwrap_or(&[]);
            format!("{{}}{}", leaf_name(entries.data_type(), rest))
        }
        DataType::Dictionary(_, value) => leaf_name(value, parts),
        _ => String::new(),
    }
}

/// Builds parquet writer properties from Veta's settings for `schema`.
fn writer_properties(
    schema: &arrow::datatypes::Schema,
    metadata: &FileMetadata,
    settings: &WriterSettings,
) -> Result<WriterProperties> {
    let d = &settings.default_column;
    let mut builder = WriterProperties::builder()
        .set_writer_version(match settings.format_version {
            FormatVersion::V1 => WriterVersion::PARQUET_1_0,
            FormatVersion::V2 => WriterVersion::PARQUET_2_0,
        })
        .set_max_row_group_row_count(Some(settings.max_row_group_rows.max(1)))
        .set_compression(to_parquet_compression(d.compression)?)
        .set_dictionary_enabled(d.dictionary)
        .set_statistics_enabled(to_statistics(d.statistics))
        .set_bloom_filter_enabled(d.bloom_filter);

    let key_value: Vec<PqKeyValue> = metadata
        .key_value
        .iter()
        .filter(|kv| kv.key != ARROW_SCHEMA_KEY)
        .map(|kv| PqKeyValue {
            key: kv.key.clone(),
            value: kv.value.clone(),
        })
        .collect();
    if !key_value.is_empty() {
        builder = builder.set_key_value_metadata(Some(key_value));
    }

    // Per leaf column, using the parquet schema the writer will produce.
    let descriptor = ArrowSchemaConverter::new().convert(schema)?;
    for leaf in descriptor.columns() {
        let path = leaf.path().clone();
        let c = settings.column(&path.string());
        builder = builder
            .set_column_compression(path.clone(), to_parquet_compression(c.compression)?)
            .set_column_dictionary_enabled(path.clone(), c.dictionary)
            .set_column_statistics_enabled(path.clone(), to_statistics(c.statistics))
            .set_column_bloom_filter_enabled(path.clone(), c.bloom_filter);
        if let Some(encoding) = to_parquet_encoding(c.encoding, leaf.physical_type()) {
            builder = builder.set_column_encoding(path, encoding);
        }
    }
    Ok(builder.build())
}

fn to_parquet_compression(c: Compression) -> Result<PqCompression> {
    Ok(match c {
        Compression::Uncompressed => PqCompression::UNCOMPRESSED,
        Compression::Snappy => PqCompression::SNAPPY,
        Compression::Gzip(level) => PqCompression::GZIP(match level {
            Some(l) => GzipLevel::try_new(l)?,
            None => GzipLevel::default(),
        }),
        Compression::Lzo => PqCompression::LZO,
        Compression::Brotli(level) => PqCompression::BROTLI(match level {
            Some(l) => BrotliLevel::try_new(l)?,
            None => BrotliLevel::default(),
        }),
        Compression::Lz4 => PqCompression::LZ4,
        Compression::Zstd(level) => PqCompression::ZSTD(match level {
            Some(l) => ZstdLevel::try_new(l)?,
            None => ZstdLevel::default(),
        }),
        Compression::Lz4Raw => PqCompression::LZ4_RAW,
    })
}

fn to_statistics(level: StatisticsLevel) -> EnabledStatistics {
    match level {
        StatisticsLevel::None => EnabledStatistics::None,
        StatisticsLevel::Chunk => EnabledStatistics::Chunk,
        StatisticsLevel::Page => EnabledStatistics::Page,
    }
}

/// The parquet encoding for `encoding`, or `None` when it is the default
/// (plain) or does not apply to the column's physical type.
fn to_parquet_encoding(encoding: Encoding, physical: Physical) -> Option<PqEncoding> {
    let (parquet, fits) = match encoding {
        Encoding::Plain => return None,
        Encoding::DeltaBinaryPacked => (
            PqEncoding::DELTA_BINARY_PACKED,
            matches!(physical, Physical::INT32 | Physical::INT64),
        ),
        Encoding::DeltaLengthByteArray => (
            PqEncoding::DELTA_LENGTH_BYTE_ARRAY,
            physical == Physical::BYTE_ARRAY,
        ),
        Encoding::DeltaByteArray => (
            PqEncoding::DELTA_BYTE_ARRAY,
            matches!(
                physical,
                Physical::BYTE_ARRAY | Physical::FIXED_LEN_BYTE_ARRAY
            ),
        ),
        Encoding::ByteStreamSplit => (
            PqEncoding::BYTE_STREAM_SPLIT,
            matches!(
                physical,
                Physical::FLOAT
                    | Physical::DOUBLE
                    | Physical::INT32
                    | Physical::INT64
                    | Physical::FIXED_LEN_BYTE_ARRAY
            ),
        ),
        Encoding::Rle => (PqEncoding::RLE, physical == Physical::BOOLEAN),
    };
    fits.then_some(parquet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Error, ErrorCode};
    use parquet::arrow::arrow_reader::{ArrowReaderMetadata, ArrowReaderOptions};
    use veta_testkit::{TempDir, fixtures};

    #[test]
    fn leaves_are_named_as_recipes_write_paths() {
        let leaves = leaf_columns(&fixtures::nested_schema()).unwrap();
        let names: Vec<_> = leaves.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "id",
                "point.x",
                "point.y",
                "tags[]",
                "path[].x",
                "path[].y",
                "scores{}.keys",
                "scores{}.values",
                "owner.name",
                "owner.home.x",
                "owner.home.y"
            ]
        );
        assert_eq!(leaves[5].column, "path");
        assert!(
            leaves[3].path.starts_with("tags.list."),
            "{}",
            leaves[3].path
        );
    }

    #[test]
    fn impossible_row_counts_are_refused() {
        let dir = TempDir::new();
        let path = dir.join("all.parquet");
        fixtures::all_types(&path);
        let file = File::open(&path).unwrap();
        let metadata = ArrowReaderMetadata::load(&file, ArrowReaderOptions::new()).unwrap();
        let footer = metadata.metadata();
        assert!(check_row_counts(footer).is_ok());
        // The first row group claiming `rows`, its columns `values` each.
        let with = |rows: i64, values: Option<i64>| {
            let rg = footer.row_group(0).clone();
            let columns = rg
                .columns()
                .iter()
                .map(|c| match values {
                    Some(v) => c.clone().into_builder().set_num_values(v).build().unwrap(),
                    None => c.clone(),
                })
                .collect();
            let rg = rg
                .into_builder()
                .set_num_rows(rows)
                .set_column_metadata(columns);
            ParquetMetaData::new(footer.file_metadata().clone(), vec![rg.build().unwrap()])
        };
        let code = |m: &ParquetMetaData| match check_row_counts(m) {
            Err(Error::Invalid(e)) => Some(e.code),
            _ => None,
        };
        assert_eq!(code(&with(-1, None)), Some(ErrorCode::FileRowCounts));
        assert_eq!(
            code(&with(1 << 62, None)),
            Some(ErrorCode::FileRowCounts),
            "more rows than values"
        );
        // Huge but consistent counts open; reading them fails later.
        assert_eq!(code(&with(1 << 62, Some(1 << 62))), None);
        // Chunks are worked out, not listed, so a huge count costs nothing.
        let chunks = crate::source::chunk_count(&[1 << 62, 5, 0]);
        assert_eq!(
            chunks,
            (1usize << 62).div_ceil(crate::source::CHUNK_ROWS) + 1
        );
    }

    #[test]
    fn small_file_opens() {
        let dir = TempDir::new();
        let path = dir.join("all.parquet");
        fixtures::all_types(&path);

        let frame = crate::read_parquet(&path, false).unwrap();
        assert_eq!(frame.num_rows().unwrap(), fixtures::ALL_TYPES_ROWS);
        assert_eq!(frame.num_columns(), 19);
        let info = frame.file_info().unwrap();
        assert_eq!(info.row_groups.len(), 1);
        assert!(info.file_size > 0);
    }

    #[test]
    fn lazy_file_reads_rows_when_needed() {
        let dir = TempDir::new();
        let path = dir.join("large.parquet");
        fixtures::large(&path, 100_000, 25_000);

        let frame = crate::read_parquet(&path, true).unwrap();
        assert_eq!(frame.num_rows().unwrap(), 100_000);
        assert_eq!(frame.head(1).unwrap().num_rows(), 1);
    }

    #[test]
    fn reads_metadata_and_writer_settings() {
        let dir = TempDir::new();
        let path = dir.join("mixed.parquet");
        fixtures::mixed_settings(&path);

        let frame = crate::read_parquet(&path, true).unwrap();
        let metadata = frame.metadata();
        for (key, value) in fixtures::MIXED_SETTINGS_METADATA {
            assert_eq!(metadata.get(key).unwrap().value.as_deref(), Some(*value));
        }
        assert!(metadata.created_by.is_some());

        let w = &frame.writer_settings();
        assert_eq!(w.max_row_group_rows, fixtures::MIXED_SETTINGS_ROW_GROUP);
        assert_eq!(w.columns.len(), 4);

        let id = w.column("id");
        assert_eq!(id.compression, Compression::Zstd(None));
        assert_eq!(id.encoding, Encoding::DeltaBinaryPacked);
        assert!(!id.dictionary);
        assert_eq!(id.statistics, StatisticsLevel::Page);

        let name = w.column("name");
        assert_eq!(name.compression, Compression::Snappy);
        assert!(name.dictionary);
        assert_eq!(name.statistics, StatisticsLevel::Chunk);

        let score = w.column("score");
        assert_eq!(score.compression, Compression::Gzip(None));
        assert_eq!(score.encoding, Encoding::ByteStreamSplit);
        assert_eq!(score.statistics, StatisticsLevel::None);

        let flag = w.column("flag");
        assert_eq!(flag.compression, Compression::Uncompressed);
        assert_eq!(flag.encoding, Encoding::Plain);
        assert!(!flag.dictionary);
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let err = crate::read_parquet("/nonexistent/x.parquet", true);
        assert!(matches!(err, Err(crate::Error::Io(_))));
    }

    #[test]
    fn non_parquet_file_is_not_parquet() {
        let dir = TempDir::new();
        let path = dir.join("bad.parquet");
        std::fs::write(&path, b"definitely not parquet").unwrap();
        let err = crate::read_parquet(&path, true).unwrap_err();
        assert_eq!(err.code(), Some(crate::error::ErrorCode::NotParquet));
        // Starting and ending as one, but broken inside: Parquet's error.
        std::fs::write(&path, b"PAR1 not really PAR1").unwrap();
        let err = crate::read_parquet(&path, true);
        assert!(matches!(err, Err(crate::Error::Parquet(_))));
    }
}
