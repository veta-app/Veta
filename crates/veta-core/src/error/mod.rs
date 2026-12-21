//! Error type shared by all of `veta-core`. Rejected commands and inputs are
//! codes with their values ([`Invalid`]); `Display` gives plain English, and
//! front ends word them in their own language from the code (decision 56).

use std::fmt;
use std::sync::Arc;

use arrow::error::ArrowError;
use parquet::errors::ParquetError;

mod codes;

pub use codes::ErrorCode;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Cloneable: library errors are shared, so a broken step can keep its error
/// and still return it.
#[derive(Debug, Clone)]
pub enum Error {
    Io(Arc<std::io::Error>),
    Parquet(Arc<ParquetError>),
    Arrow(Arc<ArrowError>),
    /// A command or input was rejected: what went wrong, as a code.
    Invalid(Invalid),
    /// A long-running computation was cancelled.
    Cancelled,
}

/// A rejected command or input: its code, the values its message names
/// (`{column}`, `{row}`, …) and the error it wraps, if any (`{cause}`).
#[derive(Debug, Clone)]
pub struct Invalid {
    pub code: ErrorCode,
    pub args: Vec<(&'static str, String)>,
    pub cause: Option<Arc<Error>>,
}

/// How a placeholder's value reads in a message: rows are counted from 0
/// in the core and from 1 where people read them (#364).
pub fn shown_value(name: &str, value: &str) -> String {
    match (name, value.parse::<usize>()) {
        ("row", Ok(row)) => (row + 1).to_string(),
        _ => value.to_owned(),
    }
}

impl Invalid {
    /// The value of the placeholder `name`.
    pub fn arg(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// An [`Error::Invalid`]: `invalid!(ColumnNotFound, column = name)`, or with
/// the error it wraps: `invalid!(RowValue, row = 3; cause = e)`.
macro_rules! invalid {
    ($code:ident $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::error::Error::Invalid($crate::error::Invalid {
            code: $crate::error::ErrorCode::$code,
            args: vec![$((stringify!($name), $value.to_string())),*],
            cause: None,
        })
    };
    ($code:ident $(, $name:ident = $value:expr)* ; cause = $cause:expr) => {
        $crate::error::Error::Invalid($crate::error::Invalid {
            code: $crate::error::ErrorCode::$code,
            args: vec![$((stringify!($name), $value.to_string())),*],
            cause: Some(::std::sync::Arc::<$crate::error::Error>::from($cause)),
        })
    };
}
pub(crate) use invalid;

/// A Parquet error's own text, without the "Parquet error: " some of its
/// kinds start with (#296).
pub fn parquet_text(e: &ParquetError) -> String {
    let text = e.to_string();
    match text.strip_prefix("Parquet error: ") {
        Some(rest) => rest.to_owned(),
        None => text,
    }
}

impl Error {
    /// The message in plain English, not capitalised, to follow a prefix
    /// such as `veta-cli: ` (#327); [`Display`](fmt::Display) gives it as a
    /// sentence.
    pub fn message(&self) -> String {
        match self {
            Error::Io(e) => format!("I/O error: {e}"),
            Error::Parquet(e) => format!("Parquet error: {}", parquet_text(e)),
            Error::Arrow(e) => format!("Arrow error: {e}"),
            Error::Invalid(invalid) => {
                let mut text = invalid.code.english().to_owned();
                for (name, value) in &invalid.args {
                    text = text.replace(&format!("{{{name}}}"), &shown_value(name, value));
                }
                if let Some(cause) = &invalid.cause {
                    text = text.replace("{cause}", &cause.message());
                }
                text
            }
            Error::Cancelled => "cancelled".into(),
        }
    }

    /// The message for a log file: as [`Display`](fmt::Display), but the
    /// values it would quote from the data (typed text, values, keys,
    /// patterns, the messages of Arrow errors, which quote values) are
    /// `…`. Column names, rows, positions, types and paths are kept.
    pub fn log_text(&self) -> String {
        /// Placeholders that never hold data.
        const KEPT: [&str; 18] = [
            "column",
            "row",
            "rows",
            "at",
            "step",
            "position",
            "max",
            "function",
            "data_type",
            "usage",
            "code",
            "zone",
            "version",
            "row_group",
            "parts",
            "format",
            "path",
            "op",
        ];
        match self {
            Error::Arrow(_) => "Arrow error: …".into(),
            Error::Invalid(invalid) => {
                let mut text = invalid.code.english().to_owned();
                for (name, value) in &invalid.args {
                    let value = if KEPT.contains(name) {
                        shown_value(name, value)
                    } else {
                        "…".into()
                    };
                    text = text.replace(&format!("{{{name}}}"), &value);
                }
                if let Some(cause) = &invalid.cause {
                    text = text.replace("{cause}", &cause.log_text());
                }
                format!("{} ({:?})", text, invalid.code)
            }
            other => other.message(),
        }
    }

    /// The code of an [`Error::Invalid`].
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Error::Invalid(invalid) => Some(invalid.code),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Messages are written lowercase to compose; show them as a
        // sentence on their own, unless they start with a value such as a
        // column name, whose case matters (#328).
        let message = self.message();
        if let Error::Invalid(invalid) = self
            && invalid.code.english().starts_with('{')
        {
            return f.write_str(&message);
        }
        let mut chars = message.chars();
        match chars.next() {
            Some(first) => write!(f, "{}{}", first.to_uppercase(), chars.as_str()),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e.as_ref()),
            Error::Parquet(e) => Some(e.as_ref()),
            Error::Arrow(e) => Some(e.as_ref()),
            Error::Invalid(invalid) => invalid
                .cause
                .as_deref()
                .map(|e| e as &(dyn std::error::Error + 'static)),
            Error::Cancelled => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(Arc::new(e))
    }
}

impl From<ParquetError> for Error {
    fn from(e: ParquetError) -> Self {
        Error::Parquet(Arc::new(e))
    }
}

impl From<ArrowError> for Error {
    fn from(e: ArrowError) -> Self {
        Error::Arrow(Arc::new(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_read_from_one() {
        let e = invalid!(RowPastEnd, row = 12, rows = 12);
        assert_eq!(e.to_string(), "Row 13 is past the last row (12)");
        assert_eq!(
            e.log_text(),
            "row 13 is past the last row (12) (RowPastEnd)"
        );
        let Error::Invalid(invalid) = &e else {
            panic!()
        };
        assert_eq!(invalid.arg("row"), Some("12"));
    }

    #[test]
    fn log_text_leaves_data_out() {
        let e = invalid!(
            CastValue,
            value = "Ana López",
            column = "name",
            data_type = "date"
        );
        assert_eq!(
            e.log_text(),
            "\"…\" in column name is not a valid date (CastValue)"
        );
        assert!(e.to_string().contains("Ana López"));
        let parquet = Error::from(ParquetError::General("bad page".into()));
        assert_eq!(parquet.to_string(), "Parquet error: bad page");
        let arrow = Error::from(ArrowError::ComputeError("secret 42".into()));
        assert_eq!(arrow.log_text(), "Arrow error: …");
        let changed = invalid!(FileChanged, file = "/home/ana/salaries.parquet");
        assert!(!changed.log_text().contains("ana"));
    }
}
