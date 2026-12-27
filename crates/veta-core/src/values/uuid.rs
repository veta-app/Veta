//! UUID columns (#363): 16 bytes that a file marks as a UUID, read as
//! `binary[16]` with Arrow's `arrow.uuid` extension type. The mark is on
//! the field, not on the type, so what shows, reads or names values asks
//! here with the field. UUIDs inside lists, structs and maps are shown as
//! the bytes they are.

use std::sync::Arc;

use arrow::array::{ArrayRef, AsArray, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::{RecordBatch, RecordBatchOptions};

use crate::error::{Error, ErrorCode, Result};

/// The name of the type of UUID columns.
const NAME: &str = "uuid";
/// Where the usual form has its dashes.
const DASHES: [usize; 4] = [8, 13, 18, 23];

/// Whether `field` holds UUIDs.
pub fn is_uuid(field: &Field) -> bool {
    field.data_type() == &DataType::FixedSizeBinary(16)
        && field.extension_type_name() == Some("arrow.uuid")
}

/// The name of `field`'s type: `uuid`, or [`type_name`]'s.
///
/// [`type_name`]: crate::display::type_name
pub fn field_type_name(field: &Field) -> String {
    match is_uuid(field) {
        true => NAME.to_owned(),
        false => crate::display::type_name(field.data_type()),
    }
}

/// `array`, the values of `field`, with UUIDs in their usual form
/// (`f47ac10b-58cc-4372-a567-0e02b2c3d479`); other arrays as they are.
pub fn uuids_as_text(field: &Field, array: &ArrayRef) -> ArrayRef {
    let bytes = match is_uuid(field) {
        true => array.as_fixed_size_binary_opt(),
        false => None,
    };
    let Some(bytes) = bytes else {
        return array.clone();
    };
    let text: StringArray = bytes.iter().map(|v| v.map(uuid_text)).collect();
    Arc::new(text)
}

/// `batch` with its UUID columns as text, to export it.
pub(crate) fn batch_uuids_as_text(batch: &RecordBatch) -> Result<RecordBatch> {
    let schema = batch.schema();
    if !schema.fields().iter().any(|f| is_uuid(f)) {
        return Ok(batch.clone());
    }
    let fields: Vec<Arc<Field>> = schema
        .fields()
        .iter()
        .map(|f| match is_uuid(f) {
            true => Arc::new(Field::new(f.name(), DataType::Utf8, f.is_nullable())),
            false => f.clone(),
        })
        .collect();
    let columns = schema
        .fields()
        .iter()
        .zip(batch.columns())
        .map(|(f, c)| uuids_as_text(f, c))
        .collect();
    let options = RecordBatchOptions::new().with_row_count(Some(batch.num_rows()));
    let schema = Arc::new(Schema::new(fields));
    Ok(RecordBatch::try_new_with_options(
        schema, columns, &options,
    )?)
}

fn uuid_text(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(36);
    for byte in bytes {
        if DASHES.contains(&text.len()) {
            text.push('-');
        }
        for digit in [byte >> 4, byte & 15] {
            text.push(char::from_digit(digit.into(), 16).unwrap_or('0'));
        }
    }
    text
}

/// The digits of a UUID in its usual form, without the dashes; other text
/// as it is.
pub(super) fn without_dashes(text: &str) -> String {
    let dashes = text.char_indices().filter(|(_, c)| *c == '-');
    match text.len() == 36 && dashes.map(|(i, _)| i).eq(DASHES) {
        true => text.replace('-', ""),
        false => text.to_owned(),
    }
}

/// [`parse_value`] for a value of `field`, whose errors name its type.
///
/// [`parse_value`]: super::parse_value
pub fn parse_field_value(text: Option<&str>, field: &Field) -> Result<ArrayRef> {
    super::parse_value(text, field.data_type()).map_err(|mut e| {
        if let Error::Invalid(invalid) = &mut e
            && invalid.code == ErrorCode::InvalidValue
            && is_uuid(field)
        {
            for (name, value) in &mut invalid.args {
                if *name == "data_type" {
                    *value = NAME.to_owned();
                }
            }
        }
        e
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::Array;
    use std::collections::HashMap;

    fn field(uuid: bool) -> Field {
        let field = Field::new("u", DataType::FixedSizeBinary(16), true);
        match uuid {
            true => field.with_metadata(HashMap::from([(
                "ARROW:extension:name".to_owned(),
                "arrow.uuid".to_owned(),
            )])),
            false => field,
        }
    }

    #[test]
    fn text_and_back() {
        let text = "f47ac10b-58cc-4372-a567-0e02b2c3d479";
        let uuid = field(true);
        let value = parse_field_value(Some(text), &uuid).unwrap();
        let plain = parse_field_value(Some(text.replace('-', "").as_str()), &uuid).unwrap();
        assert_eq!(&value, &plain);
        assert_eq!(
            uuids_as_text(&uuid, &value).as_string::<i32>().value(0),
            text
        );
        assert_eq!(field_type_name(&uuid), "uuid");
        let missing = parse_field_value(None, &uuid).unwrap();
        assert!(uuids_as_text(&uuid, &missing).is_null(0));

        // Other 16 bytes (a hash) stay bytes.
        let hash = field(false);
        assert_eq!(&uuids_as_text(&hash, &value), &value);
        assert_eq!(field_type_name(&hash), "binary[16]");
    }

    #[test]
    fn wrong_text_names_the_type() {
        for text in ["f47ac10b", "f47ac10b58cc-4372-a567-0e02b2c3d479-", "é"] {
            let error = parse_field_value(Some(text), &field(true)).unwrap_err();
            assert_eq!(error.to_string(), format!("\"{text}\" is not a valid uuid"));
        }
    }
}
