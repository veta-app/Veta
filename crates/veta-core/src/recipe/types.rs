//! Types files: the type of each column as JSON, for a file that doesn't
//! say them (a CSV, #376).

use arrow::datatypes::DataType;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{FORMAT, type_text};
use crate::error::{Result, invalid};
use crate::transforms::cast::{Cast, CastOptions, OnError};

/// A column's type with how its text is written; what it leaves out is as
/// for the other columns.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Typed {
    #[serde(rename = "type", with = "type_text")]
    to: DataType,
    decimal: Option<char>,
    thousands: Option<char>,
    format: Option<String>,
    on_error: Option<OnError>,
}

/// The types in `text`, for [`cast_columns`](crate::DataFrame::cast_columns):
/// a JSON object with the type of each column, alone or with how its values
/// are written where that differs from `options`:
///
/// ```json
/// {
///   "price": "float64",
///   "added": { "type": "date", "format": "%d/%m/%Y" },
///   "total": { "type": "float64", "decimal": ",", "thousands": "." },
///   "units": { "type": "int64", "on_error": "error_column" }
/// }
/// ```
pub fn types_from_json(text: &str, options: &CastOptions) -> Result<Vec<Cast>> {
    if !text.trim_start().starts_with('{') {
        return Err(invalid!(NotTypes));
    }
    let types: Map<String, Value> =
        serde_json::from_str(text).map_err(|e| invalid!(Types, error = e))?;
    // A recipe is JSON too, and easily taken for this.
    if types.get("format").and_then(Value::as_str) == Some(FORMAT) {
        return Err(invalid!(NotTypes));
    }
    types
        .into_iter()
        .map(|(column, value)| {
            let value = match value {
                Value::String(_) => Value::Object(Map::from_iter([("type".to_owned(), value)])),
                Value::Object(_) => value,
                _ => return Err(invalid!(NotTypes)),
            };
            let typed: Typed = serde_json::from_value(value)
                .map_err(|e| invalid!(TypesColumn, column = column, error = e))?;
            let mut cast = Cast::new(
                &column,
                typed.to,
                &CastOptions {
                    decimal: typed.decimal.unwrap_or(options.decimal),
                    thousands: typed.thousands.or(options.thousands),
                    format: options.format.clone(),
                    on_error: typed.on_error.unwrap_or(options.on_error),
                },
            );
            // Its own format even for a type that has none, to be told so.
            cast.options.format = typed.format.or(cast.options.format);
            Ok(cast)
        })
        .collect()
}
