//! Messages shown in the banner area, each with a line for the log that
//! holds no data (decision 123).

use crate::i18n::errors::error_text;
use crate::i18n::{tr, tr_count, tr_with};
use std::fmt::{self, Display};

/// A banner: the text the user reads, and what the log says about it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Banner {
    /// As shown, in the user's language; may quote values or paths.
    pub(crate) text: String,
    /// The message tag, plus a core error's data-free text when there is one.
    pub(crate) log: String,
    /// Something to know rather than something that failed, such as an
    /// import's values that didn't fit (#315): shown amber, not red.
    pub(crate) warning: bool,
}

impl Banner {
    /// The fixed message `tag`.
    pub(crate) fn new(tag: &str) -> Self {
        Self {
            text: tr(tag),
            log: tag.to_owned(),
            warning: false,
        }
    }

    /// Message `tag` with `values` filled in; only the tag is logged.
    pub(crate) fn with(tag: &str, values: &[(&str, &dyn Display)]) -> Self {
        Self {
            text: tr_with(tag, values),
            log: tag.to_owned(),
            warning: false,
        }
    }

    /// A warning: message `tag` in its one or many form for `n` (see
    /// [`tr_count`]), with `values`; only the tag is logged.
    pub(crate) fn warning(tag: &str, n: i64, values: &[(&str, &dyn Display)]) -> Self {
        Self {
            text: tr_count(tag, n, values),
            log: tag.to_owned(),
            warning: true,
        }
    }

    /// Message `tag` with `values` and `error` (as `{error}`) filled in;
    /// the log has the tag and the error without its data.
    pub(crate) fn failed(
        tag: &str,
        values: &[(&str, &dyn Display)],
        error: &veta_core::Error,
    ) -> Self {
        let shown = error_text(error);
        let mut all = values.to_vec();
        all.push(("error", &shown));
        Self {
            text: tr_with(tag, &all),
            log: format!("{tag}: {}", error.log_text()),
            warning: false,
        }
    }

    /// Like [`Banner::failed`], for an I/O error.
    pub(crate) fn io(tag: &str, values: &[(&str, &dyn Display)], error: std::io::Error) -> Self {
        Self::failed(tag, values, &veta_core::Error::from(error))
    }

    /// A core error on its own.
    pub(crate) fn error(error: &veta_core::Error) -> Self {
        Self {
            text: error_text(error),
            log: error.log_text(),
            warning: false,
        }
    }
}

impl Display for Banner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banners_log_no_data() {
        let error = veta_core::Error::from(std::io::Error::other("secret"));
        let banner = Banner::failed(
            "ST_MSG_OPEN_FAILED",
            &[("path", &"/home/ana/x.csv")],
            &error,
        );
        assert!(!banner.log.contains("ana"), "{}", banner.log);
        assert!(banner.log.starts_with("ST_MSG_OPEN_FAILED"));
        let banner = Banner::with("ST_MSG_RECENT_GONE", &[("path", &"/home/ana/x.csv")]);
        assert_eq!(banner.log, "ST_MSG_RECENT_GONE");
    }
}
