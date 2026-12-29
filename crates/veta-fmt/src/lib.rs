//! Display formatting shared by Veta's front ends (the GUI and the CLI):
//! sizes, shortened values, statistics and alignment. `veta-core` holds the
//! model and its data; how it reads on screen lives here or in each front
//! end (DECISIONS 53, 54).

use veta_core::arrow::array::{Array, ArrayRef};
use veta_core::arrow::datatypes::DataType;
use veta_core::arrow::util::display::array_value_to_string;
use veta_core::stats::ColumnStats;

/// Whether values of this type read best right-aligned.
pub fn is_numeric(data_type: &DataType) -> bool {
    data_type.is_numeric() || matches!(data_type, DataType::Dictionary(_, v) if v.is_numeric())
}

/// Shortens `value` to at most `max` characters for display, noting how much
/// was cut, e.g. `abcdef… (1.2 KiB)`.
pub fn abbreviate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_owned();
    }
    let head: String = value.chars().take(max).collect();
    format!("{head}… ({})", human_bytes(value.len() as u64))
}

/// Formats a byte count with binary units, e.g. `1.5 MiB`.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// A mean or deviation for display: up to 4 decimals, trailing zeros
/// trimmed; scientific notation for very large or small values.
pub fn format_float(x: f64) -> String {
    let magnitude = x.abs();
    if magnitude != 0.0 && !(1e-4..1e15).contains(&magnitude) {
        return format!("{x:.4e}");
    }
    let text = format!("{x:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// A statistic held as a one-value array (min, max, mean, …) for display:
/// floats as [`format_float`], durations as cells show them
/// (`1 day 02:03:04`), other values as Arrow shows them.
pub fn format_stat_value(value: &ArrayRef) -> String {
    use veta_core::arrow::array::AsArray;
    use veta_core::arrow::datatypes::Float64Type;
    if value.is_empty() || value.is_null(0) {
        return String::new();
    }
    match value.data_type() {
        DataType::Float64 => format_float(value.as_primitive::<Float64Type>().value(0)),
        DataType::Duration(_) => {
            let text = veta_core::display::durations_as_text(value);
            array_value_to_string(text.as_ref(), 0).unwrap_or_default()
        }
        _ => array_value_to_string(value.as_ref(), 0).unwrap_or_default(),
    }
}

/// A standard deviation for display: as [`format_stat_value`], lengths of
/// time (of dates, times and durations) as [`format_duration`].
pub fn format_std_dev(value: &ArrayRef) -> String {
    use veta_core::arrow::array::AsArray;
    use veta_core::arrow::compute::cast;
    use veta_core::arrow::datatypes::{DurationMillisecondType, TimeUnit};
    let millis = DataType::Duration(TimeUnit::Millisecond);
    match value.data_type() {
        DataType::Duration(_) if !value.is_empty() && value.is_valid(0) => {
            match cast(value, &millis) {
                Ok(v) => format_duration(
                    v.as_primitive::<DurationMillisecondType>().value(0) as f64 / 1_000.0,
                ),
                Err(_) => format_stat_value(value),
            }
        }
        _ => format_stat_value(value),
    }
}

/// A length of time in seconds for display (a standard deviation), as
/// cells show durations: `845 days 21:16:34`, `00:00:12.5`. To the second
/// from a minute up, to the millisecond below.
pub fn format_duration(seconds: f64) -> String {
    let seconds = match seconds.abs() >= 60.0 {
        true => seconds.round(),
        false => seconds,
    };
    let millis = (seconds * 1_000.0).round() as i64;
    veta_core::display::duration_text(millis, veta_core::arrow::datatypes::TimeUnit::Millisecond)
}

/// The median for display (`~` when estimated from a sample).
pub fn format_median(stats: &ColumnStats) -> Option<String> {
    let q = stats.quartiles.as_ref()?;
    Some(format!(
        "{}{}",
        estimate_mark(q.estimated),
        format_stat_value(&q.median)
    ))
}

/// The first and third quartiles for display, `q1 – q3`.
pub fn format_quartiles(stats: &ColumnStats) -> Option<String> {
    let q = stats.quartiles.as_ref()?;
    Some(format!(
        "{}{} – {}",
        estimate_mark(q.estimated),
        format_stat_value(&q.low),
        format_stat_value(&q.high)
    ))
}

fn estimate_mark(estimated: bool) -> &'static str {
    if estimated { "~" } else { "" }
}

/// A frequent value and its count for display: `value (count)`, the
/// value shortened to `max` characters and the count marked `~` when
/// estimated.
pub fn format_top_value(value: &veta_core::stats::TopValue, estimated: bool, max: usize) -> String {
    format!(
        "{} ({}{})",
        abbreviate(&format_stat_value(&value.value), max),
        estimate_mark(estimated),
        value.count
    )
}

/// The distinct count for display (`~` when estimated).
pub fn format_distinct(stats: &ColumnStats) -> Option<String> {
    let n = stats.distinct?;
    Some(if stats.distinct_estimated {
        format!("~{n}")
    } else {
        n.to_string()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn abbreviates_long_values() {
        assert_eq!(abbreviate("short", 10), "short");
        assert_eq!(abbreviate(&"x".repeat(2048), 3), "xxx… (2.0 KiB)");
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(12.5), "00:00:12.5");
        assert_eq!(format_duration(90.0), "00:01:30");
        assert_eq!(format_duration(7500.0), "02:05:00");
        assert_eq!(
            format_duration(-3.0 * 86_400.0 - 4.0 * 3600.0),
            "-3 days 04:00:00"
        );
        // A deviation to the second, or the millisecond below a minute.
        use veta_core::arrow::array::{DurationMicrosecondArray, Float64Array};
        let deviation = |micros: i64| {
            let value: ArrayRef = Arc::new(DurationMicrosecondArray::from(vec![micros]));
            format_std_dev(&value)
        };
        assert_eq!(deviation(512_743_222_286), "5 days 22:25:43");
        assert_eq!(deviation(1_500_400), "00:00:01.5");
        let number: ArrayRef = Arc::new(Float64Array::from(vec![1.25]));
        assert_eq!(format_std_dev(&number), "1.25");
    }

    #[test]
    fn byte_sizes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn floats() {
        assert_eq!(format_float(99_999.5), "99999.5");
        assert_eq!(format_float(1.0 / 3.0), "0.3333");
        assert_eq!(format_float(2.0), "2");
        assert_eq!(format_float(-0.00001), "-1.0000e-5");
        assert_eq!(format_float(0.0), "0");
    }

    #[test]
    fn numeric_types_align_right() {
        assert!(is_numeric(&DataType::Float64));
        assert!(!is_numeric(&DataType::Utf8));
    }
}
