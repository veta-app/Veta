//! The type a text column most likely holds, with how to read it: what
//! Change Type starts from (#338).

use arrow::array::{Array, ArrayRef, AsArray};
use arrow::datatypes::{DataType, TimeUnit};

use super::{Cast, CastOptions};
use crate::files::convert::{Wholes, offset_type};

/// Ways to write dates that aren't ISO 8601. Two-digit years first: with
/// `%Y`, `26` would be the year 26. Where day and month could be either,
/// the day comes first.
const DATES: [&str; 12] = [
    "%d/%m/%y",
    "%m/%d/%y",
    "%d.%m.%y",
    "%d-%m-%y",
    "%d/%m/%Y",
    "%m/%d/%Y",
    "%d.%m.%Y",
    "%d-%m-%Y",
    "%Y/%m/%d",
    "%d %b %Y",
    "%b %d, %Y",
    "%Y%m%d",
];

impl Cast {
    /// The cast that reads most of `sample` (text values of `column`), if
    /// it reads more than half of those that aren't blank.
    pub fn guess(column: &str, sample: &ArrayRef) -> Option<Cast> {
        let text = arrow::compute::cast(sample, &DataType::Utf8).ok()?;
        let values: Vec<&str> = text
            .as_string_opt::<i32>()?
            .iter()
            .flatten()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if values.is_empty() {
            return None;
        }
        let blank = text.len() - text.null_count() - values.len();
        let mut best: Option<(Cast, usize)> = None;
        for (to, options) in candidates(&values) {
            let cast = Cast {
                column: column.to_owned(),
                to,
                options,
            };
            // Blank values never convert.
            let failed = cast.preview(&text).failed.saturating_sub(blank);
            if failed * 2 < values.len() && best.as_ref().is_none_or(|(_, f)| failed < *f) {
                best = Some((cast, failed));
            }
            if failed == 0 {
                break;
            }
        }
        let (mut cast, _) = best?;
        if cast.to == DataType::Float64 {
            // Whole numbers too large for int64 would lose digits (#325).
            let mut wholes = Wholes::default();
            values.iter().for_each(|v| wholes.add(v));
            cast.to = wholes.large_type().unwrap_or(cast.to);
        }
        if cast.options.format.is_none() {
            // Times with an offset are in UTC, and stay text when only some
            // have one (#371).
            cast.to = offset_type(&cast.to, values.iter().copied()).unwrap_or(cast.to);
        }
        Some(cast)
    }
}

/// The types to try, the likelier first (it wins a tie).
fn candidates(values: &[&str]) -> Vec<(DataType, CastOptions)> {
    let number = |to: DataType, decimal, thousands| {
        let options = CastOptions {
            decimal,
            thousands,
            ..CastOptions::default()
        };
        (to, options)
    };
    let mut all = vec![
        number(DataType::Int64, '.', None),
        number(DataType::Float64, '.', None),
    ];
    // A separator is one of thousands only when it always stands before
    // three digits: read as such, "3,5" would be 35.
    if grouped(values, ',', '.') {
        all.push(number(DataType::Int64, '.', Some(',')));
        all.push(number(DataType::Float64, '.', Some(',')));
    }
    all.push(number(DataType::Float64, ',', None));
    if grouped(values, '.', ',') {
        all.push(number(DataType::Float64, ',', Some('.')));
    }
    all.push((DataType::Boolean, CastOptions::default()));
    let dated = |to: DataType, format: Option<String>| {
        let options = CastOptions {
            format,
            ..CastOptions::default()
        };
        (to, options)
    };
    let timed = values.iter().filter(|v| v.contains(':')).count() * 2 > values.len();
    if timed {
        let timestamp = DataType::Timestamp(TimeUnit::Microsecond, None);
        all.push(dated(timestamp.clone(), None));
        for date in DATES {
            for time in ["%H:%M:%S", "%H:%M"] {
                all.push(dated(timestamp.clone(), Some(format!("{date} {time}"))));
            }
        }
        all.push(dated(DataType::Time64(TimeUnit::Microsecond), None));
    } else {
        all.push(dated(DataType::Date32, None));
        all.extend(DATES.map(|f| dated(DataType::Date32, Some(f.to_owned()))));
    }
    all
}

/// Whether some numbers in `values` use `separator` between groups of three
/// digits, and none uses it elsewhere.
fn grouped(values: &[&str], separator: char, decimal: char) -> bool {
    let mut any = false;
    for value in values {
        let digits = value.trim_start_matches(['-', '+']);
        let whole = digits.split(decimal).next().unwrap_or_default();
        if !digits.contains(separator) || !digits.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let mut groups = whole.split(separator);
        let first = groups.next().unwrap_or_default().len();
        let three = |g: &str| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit());
        // Not after the decimal separator either.
        let after = digits[whole.len()..].contains(separator);
        if !(1..=3).contains(&first) || !groups.all(three) || after {
            return false;
        }
        any = true;
    }
    any
}
