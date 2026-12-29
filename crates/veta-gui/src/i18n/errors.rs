//! Errors from `veta-core` in the app's language: each error code is the
//! tag `ERR_<CODE>` (e.g. `ERR_COLUMN_NOT_FOUND`), with the error's values
//! for its placeholders (decision 56).

use veta_core::Error;
use veta_core::error::ErrorCode;

use super::{Translations, tr, tr_with};

/// `error` as a sentence in the app's language.
/// An I/O error as the user reads it (`ERR_IO`).
pub fn io_text(error: std::io::Error) -> String {
    error_text(&Error::from(error))
}

pub fn error_text(error: &Error) -> String {
    let text = message(error);
    // A text that starts with a value (a column name) keeps its case (#328).
    if starts_with_value(error) {
        return text;
    }
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

/// Whether `error`'s text starts with one of its values (`{column} …`).
fn starts_with_value(error: &Error) -> bool {
    let Error::Invalid(invalid) = error else {
        return false;
    };
    let tag = error_tag(invalid.code);
    let has = Translations::global().has(&tag);
    let template = match has {
        true => tr(&tag),
        false => invalid.code.english().to_owned(),
    };
    template.starts_with('{')
}

/// The tag of an error code: `ColumnNotFound` → `ERR_COLUMN_NOT_FOUND`.
pub fn error_tag(code: ErrorCode) -> String {
    let mut tag = String::from("ERR_");
    for (i, c) in code.name().chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            tag.push('_');
        }
        tag.push(c.to_ascii_uppercase());
    }
    tag
}

/// The message, not capitalised (to compose with others).
fn message(error: &Error) -> String {
    match error {
        // The common kinds in words of our own, the same on every system
        // and translated (#305); the system's text for the rest.
        Error::Io(e) => match e.kind() {
            std::io::ErrorKind::NotFound => tr("ERR_IO_NOT_FOUND"),
            std::io::ErrorKind::PermissionDenied => tr("ERR_IO_ACCESS_DENIED"),
            std::io::ErrorKind::IsADirectory => tr("ERR_IO_IS_FOLDER"),
            std::io::ErrorKind::AlreadyExists => tr("ERR_IO_EXISTS"),
            _ => tr_with("ERR_IO", &[("error", e)]),
        },
        Error::Parquet(e) => tr_with(
            "ERR_PARQUET",
            &[("error", &veta_core::error::parquet_text(e))],
        ),
        Error::Arrow(e) => tr_with("ERR_ARROW", &[("error", e)]),
        Error::Cancelled => tr("ERR_CANCELLED"),
        Error::Invalid(invalid) => {
            let tag = error_tag(invalid.code);
            // A code without a text yet reads in the core's English. The
            // lock is released before `tr` takes it again: a second read
            // while a language change waits would deadlock.
            let has = Translations::global().has(&tag);
            let mut text = match has {
                true => tr(&tag),
                false => invalid.code.english().to_owned(),
            };
            for (name, value) in &invalid.args {
                let value = match (invalid.code, *name) {
                    (
                        ErrorCode::InvalidValue | ErrorCode::CastValue | ErrorCode::NestedValueType,
                        "data_type",
                    ) => number_type(value),
                    _ => value.clone(),
                };
                text = text.replace(&format!("{{{name}}}"), &value);
            }
            if let Some(cause) = &invalid.cause {
                text = text.replace("{cause}", &message(cause));
            }
            text
        }
    }
}

/// The type called `name`, with numbers in words, as in the lists of
/// types: `int64` → "whole number (int64)".
fn number_type(name: &str) -> String {
    let tag = match name.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "int" | "uint" => "ERR_TYPE_WHOLE",
        "float" => "ERR_TYPE_DECIMAL",
        _ => return name.to_owned(),
    };
    tr_with(tag, &[("type", &name)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_errors_in_plain_words() {
        let missing = Error::from(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(error_text(&missing), "No such file or folder");
    }

    #[test]
    fn number_types_in_words() {
        let error = |data_type: &str| {
            error_text(&Error::Invalid(veta_core::error::Invalid {
                code: ErrorCode::InvalidValue,
                args: vec![("value", "abc".into()), ("data_type", data_type.into())],
                cause: None,
            }))
        };
        assert_eq!(
            error("int64"),
            "\"abc\" is not a valid whole number (int64)"
        );
        assert_eq!(
            error("float32"),
            "\"abc\" is not a valid decimal number (float32)"
        );
        assert_eq!(error("date"), "\"abc\" is not a valid date");
    }

    #[test]
    fn column_names_keep_their_case() {
        let error = Error::Invalid(veta_core::error::Invalid {
            code: ErrorCode::NotStructColumn,
            args: vec![("column", "customer".into())],
            cause: None,
        });
        assert!(
            error_text(&error).starts_with("customer "),
            "{}",
            error_text(&error)
        );
    }

    #[test]
    fn tags_and_english() {
        assert_eq!(error_tag(ErrorCode::ColumnNotFound), "ERR_COLUMN_NOT_FOUND");
        let error = Error::Invalid(veta_core::error::Invalid {
            code: ErrorCode::RowColumn,
            args: vec![("row", "3".into()), ("column", "id".into())],
            cause: Some(std::sync::Arc::new(Error::Invalid(
                veta_core::error::Invalid {
                    code: ErrorCode::ExpectedNumber,
                    args: Vec::new(),
                    cause: None,
                },
            ))),
        });
        // Same words as the core's English while the app is in English.
        assert_eq!(error_text(&error), error.to_string());
    }
}
