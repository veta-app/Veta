//! Durations as text, as PostgreSQL writes intervals (#311): `00:00:01.5`,
//! `01:05:00`, `1 day 02:03:04`, `-3 days 00:00:00`. Arrow's own text
//! (ISO 8601, `PT86400S`) is hard to read; typing takes both.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, StringArray};
use arrow::datatypes::{
    DataType, DurationMicrosecondType, DurationMillisecondType, DurationNanosecondType,
    DurationSecondType, TimeUnit,
};

/// Units of `unit` in a second.
fn per_second(unit: TimeUnit) -> u128 {
    match unit {
        TimeUnit::Second => 1,
        TimeUnit::Millisecond => 1_000,
        TimeUnit::Microsecond => 1_000_000,
        TimeUnit::Nanosecond => 1_000_000_000,
    }
}

/// Digits of a second `unit` holds.
fn digits(unit: TimeUnit) -> usize {
    match unit {
        TimeUnit::Second => 0,
        TimeUnit::Millisecond => 3,
        TimeUnit::Microsecond => 6,
        TimeUnit::Nanosecond => 9,
    }
}

/// `value` (in `unit`) as `[-][N day[s] ]hh:mm:ss[.fraction]`.
pub fn duration_text(value: i64, unit: TimeUnit) -> String {
    let per = per_second(unit);
    let whole = u128::from(value.unsigned_abs());
    let (seconds, fraction) = (whole / per, whole % per);
    let (days, h, m, s) = (
        seconds / 86_400,
        seconds / 3_600 % 24,
        seconds / 60 % 60,
        seconds % 60,
    );
    let mut text = String::new();
    if value < 0 {
        text.push('-');
    }
    if days > 0 {
        let plural = if days == 1 { "" } else { "s" };
        text.push_str(&format!("{days} day{plural} "));
    }
    text.push_str(&format!("{h:02}:{m:02}:{s:02}"));
    if fraction > 0 {
        let fraction = format!("{fraction:0width$}", width = digits(unit));
        text.push('.');
        text.push_str(fraction.trim_end_matches('0'));
    }
    text
}

/// `array` with its durations as text, nulls kept; other arrays as they
/// are.
pub fn durations_as_text(array: &ArrayRef) -> ArrayRef {
    let DataType::Duration(unit) = array.data_type() else {
        return array.clone();
    };
    let unit = *unit;
    let values: Vec<Option<i64>> = match unit {
        TimeUnit::Second => array.as_primitive::<DurationSecondType>().iter().collect(),
        TimeUnit::Millisecond => array
            .as_primitive::<DurationMillisecondType>()
            .iter()
            .collect(),
        TimeUnit::Microsecond => array
            .as_primitive::<DurationMicrosecondType>()
            .iter()
            .collect(),
        TimeUnit::Nanosecond => array
            .as_primitive::<DurationNanosecondType>()
            .iter()
            .collect(),
    };
    let text: StringArray = values
        .into_iter()
        .map(|v| v.map(|v| duration_text(v, unit)))
        .collect();
    Arc::new(text)
}

/// A duration typed as shown (`1 day 02:03:04.5`, `01:05`, `-00:00:02`), as
/// seconds (`90`, `1.5`) or in ISO 8601 (`PT1M30S`, `P1DT2H`), in `unit`.
/// `None` if it isn't one, or has more decimals than `unit` keeps.
pub fn parse_duration(text: &str, unit: TimeUnit) -> Option<i64> {
    let text = text.trim();
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    // Whole seconds and the fraction in `unit`.
    let (seconds, fraction) = if rest.starts_with(['P', 'p']) {
        iso(&rest[1..], unit)?
    } else {
        shown(rest, unit)?
    };
    let total = i128::from(seconds)
        .checked_mul(per_second(unit) as i128)?
        .checked_add(fraction as i128)?;
    let total = if negative { -total } else { total };
    i64::try_from(total).ok()
}

/// `[N day[s]] [hh:mm[:ss[.f]] | seconds]`.
fn shown(text: &str, unit: TimeUnit) -> Option<(i64, u128)> {
    let mut days = 0;
    let mut rest = text;
    if let Some((number, after)) = text.split_once(char::is_whitespace) {
        let after = after.trim_start();
        let word = after.split_whitespace().next()?;
        if word.eq_ignore_ascii_case("day") || word.eq_ignore_ascii_case("days") {
            days = number.parse::<i64>().ok()?;
            rest = after[word.len()..].trim();
        }
    }
    let (clock, fraction) = match rest.split_once('.') {
        Some((clock, fraction)) => (clock, fraction),
        None => (rest, ""),
    };
    let parts: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        clock.split(':').collect()
    };
    let numbers: Vec<i64> = parts
        .iter()
        .map(|p| p.parse::<i64>().ok().filter(|n| *n >= 0))
        .collect::<Option<_>>()?;
    let seconds = match numbers.as_slice() {
        [] if days > 0 && fraction.is_empty() => 0,
        [s] => *s,
        [h, m] if *m < 60 => h * 3_600 + m * 60,
        [h, m, s] if *m < 60 && *s < 60 => h * 3_600 + m * 60 + s,
        _ => return None,
    };
    // A fraction goes with seconds, not with `hh:mm`.
    if numbers.len() == 2 && !fraction.is_empty() {
        return None;
    }
    Some((
        days.checked_mul(86_400)?.checked_add(seconds)?,
        fraction_in(fraction, unit)?,
    ))
}

/// ISO 8601 after the `P`: `[nW][nD][T[nH][nM][n[.f]S]]`.
fn iso(text: &str, unit: TimeUnit) -> Option<(i64, u128)> {
    let (date, time) = match text.split_once(['T', 't']) {
        Some((date, time)) => (date, Some(time)),
        None => (text, None),
    };
    let mut seconds: i64 = 0;
    let mut fraction = 0;
    let mut any = false;
    let mut number = String::new();
    for c in date.chars() {
        match c.to_ascii_uppercase() {
            '0'..='9' => number.push(c),
            'W' => seconds += number.parse::<i64>().ok()?.checked_mul(604_800)?,
            'D' => seconds += number.parse::<i64>().ok()?.checked_mul(86_400)?,
            _ => return None,
        }
        if c.is_ascii_alphabetic() {
            number.clear();
            any = true;
        }
    }
    if !number.is_empty() {
        return None;
    }
    for c in time.unwrap_or_default().chars() {
        match c.to_ascii_uppercase() {
            '0'..='9' | '.' => number.push(c),
            'H' => seconds += number.parse::<i64>().ok()?.checked_mul(3_600)?,
            'M' => seconds += number.parse::<i64>().ok()?.checked_mul(60)?,
            'S' => {
                let (whole, part) = number.split_once('.').unwrap_or((&number, ""));
                seconds += whole.parse::<i64>().ok()?;
                fraction = fraction_in(part, unit)?;
            }
            _ => return None,
        }
        if c.is_ascii_alphabetic() {
            number.clear();
            any = true;
        }
    }
    (any && number.is_empty()).then_some((seconds, fraction))
}

/// Digits after the point as units of `unit`; `None` if there are more
/// than it keeps (trailing zeros aside).
fn fraction_in(digits_text: &str, unit: TimeUnit) -> Option<u128> {
    let kept = digits_text.trim_end_matches('0');
    if !kept.chars().all(|c| c.is_ascii_digit()) || kept.len() > digits(unit) {
        return None;
    }
    let padded = format!("{kept:0<width$}", width = digits(unit));
    if padded.is_empty() {
        return Some(0);
    }
    padded.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_as_postgresql_writes_intervals() {
        let ms = TimeUnit::Millisecond;
        assert_eq!(duration_text(1_500, ms), "00:00:01.5");
        assert_eq!(duration_text(3_900_000, ms), "01:05:00");
        assert_eq!(duration_text(86_400_000, ms), "1 day 00:00:00");
        assert_eq!(duration_text(93_784_500, ms), "1 day 02:03:04.5");
        assert_eq!(duration_text(-3 * 86_400_000, ms), "-3 days 00:00:00");
        assert_eq!(duration_text(0, TimeUnit::Second), "00:00:00");
        assert_eq!(duration_text(1, TimeUnit::Nanosecond), "00:00:00.000000001");
        assert_eq!(
            duration_text(i64::MIN, TimeUnit::Nanosecond),
            "-106751 days 23:47:16.854775808"
        );
    }

    #[test]
    fn read_back_as_shown_as_seconds_or_iso() {
        let ms = TimeUnit::Millisecond;
        for value in [1_500, 3_900_000, 86_400_000, 93_784_500, -259_200_000, 0] {
            assert_eq!(parse_duration(&duration_text(value, ms), ms), Some(value));
        }
        assert_eq!(parse_duration("90", ms), Some(90_000));
        assert_eq!(parse_duration("1.25", ms), Some(1_250));
        assert_eq!(parse_duration("01:05", ms), Some(3_900_000));
        assert_eq!(parse_duration("2 days", ms), Some(172_800_000));
        assert_eq!(parse_duration("PT1M", ms), Some(60_000));
        assert_eq!(parse_duration("P1DT2H0.5S", ms), Some(93_600_500));
        assert_eq!(parse_duration("-PT1.5S", ms), Some(-1_500));
        // More decimals than milliseconds keep, or not a duration.
        assert_eq!(parse_duration("0.0005", ms), None);
        assert_eq!(parse_duration("1:75", ms), None);
        assert_eq!(parse_duration("P", ms), None);
        assert_eq!(parse_duration("abc", ms), None);
        assert_eq!(parse_duration("1 week", ms), None);
    }
}
