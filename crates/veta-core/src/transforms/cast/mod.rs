//! Changing columns' types, with locale options for reading text.

mod guess;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, AsArray, Date32Array, OffsetSizeTrait, StringArray, TimestampMicrosecondArray,
    TimestampMillisecondArray, TimestampNanosecondArray, TimestampSecondArray,
};
use arrow::compute::{CastOptions as ArrowCastOptions, can_cast_types, cast_with_options};
use arrow::datatypes::{DataType, Field, Schema, TimeUnit};
use arrow::record_batch::{RecordBatch, RecordBatchOptions};

use crate::display::{type_name, values_json};
use crate::error::{Result, invalid};
use crate::values::is_text;

/// Converts `column` to type `to`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cast {
    pub column: String,
    #[serde(rename = "type", with = "crate::recipe::type_text")]
    pub to: DataType,
    #[serde(default)]
    pub options: CastOptions,
}

/// How text is read when converting it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CastOptions {
    /// Decimal separator in numbers.
    pub decimal: char,
    /// Thousands separator in numbers, removed before parsing.
    pub thousands: Option<char>,
    /// Date/time format (`%d/%m/%Y`, …); `None` reads ISO 8601.
    pub format: Option<String>,
    pub on_error: OnError,
}

impl Default for CastOptions {
    fn default() -> Self {
        Self {
            decimal: '.',
            thousands: None,
            format: None,
            on_error: OnError::Null,
        }
    }
}

/// What happens to values that can't be converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    /// They become null.
    Null,
    /// Reading (and saving) fails.
    Fail,
    /// They become null, and the original text goes to an extra column.
    ErrorColumn,
}

impl OnError {
    pub const ALL: [OnError; 3] = [Self::Null, Self::Fail, Self::ErrorColumn];
}

/// Values that failed to convert in a sample.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CastPreview {
    pub checked: usize,
    pub failed: usize,
    /// A few of the failed values, as text.
    pub examples: Vec<String>,
}

impl Cast {
    /// `column` to `to`, reading text as `options` say; their date format
    /// is left out for a type that has none, so one set of options does for
    /// all the columns of a file.
    pub fn new(column: &str, to: DataType, options: &CastOptions) -> Self {
        let dated = matches!(to, DataType::Date32 | DataType::Timestamp(..));
        Self {
            column: column.to_owned(),
            to,
            options: CastOptions {
                format: options.format.clone().filter(|_| dated),
                ..options.clone()
            },
        }
    }

    /// Name of the extra column holding values that failed to convert.
    pub fn error_column(&self) -> String {
        format!("{} errors", self.column)
    }

    /// Whether the cast can convert a column of type `from`.
    fn check(&self, from: &DataType) -> Result<()> {
        let readable = if is_text(from) {
            // Nested values are read from JSON text.
            self.to.is_nested() || can_cast_types(&DataType::Utf8, &self.to)
        } else {
            can_cast_types(from, &self.to)
        };
        if !readable {
            return Err(invalid!(
                CastImpossible,
                column = self.column,
                from = type_name(from),
                to = type_name(&self.to)
            ));
        }
        if let Some(format) = &self.options.format {
            if !matches!(self.to, DataType::Date32 | DataType::Timestamp(..)) {
                return Err(invalid!(FormatOnlyDates));
            }
            if !is_text(from) {
                return Err(invalid!(FormatOnlyText));
            }
            check_format(format)?;
        }
        if self.options.thousands == Some(self.options.decimal) {
            return Err(invalid!(SeparatorsEqual));
        }
        Ok(())
    }

    /// `input` (values of the column) converted, with the text of those
    /// that failed when they go to an error column.
    fn run(&self, input: &ArrayRef) -> Result<(ArrayRef, Option<ArrayRef>)> {
        let output = self.convert(input)?;
        if self.options.on_error == OnError::Null {
            return Ok((output, None));
        }
        let failed = failures(input, &output);
        if self.options.on_error == OnError::Fail {
            return match failed.first() {
                Some(&row) => Err(invalid!(
                    CastValue,
                    value = text_at(input, row),
                    column = self.column,
                    data_type = type_name(&self.to)
                )),
                None => Ok((output, None)),
            };
        }
        // The failing values as text, the column converted once.
        let text = match failed.is_empty() {
            true => None,
            false => Some(as_text(input)?),
        };
        let mut errors: Vec<Option<&str>> = vec![None; input.len()];
        for &row in &failed {
            errors[row] = text.as_ref().map(|t| t.value(row));
        }
        Ok((output, Some(Arc::new(StringArray::from(errors)))))
    }

    /// How many of `input`'s values don't convert.
    pub(crate) fn failed(&self, input: &ArrayRef) -> Result<usize> {
        let output = self.convert(input)?;
        Ok(failures(input, &output).len())
    }

    /// Tries the conversion on `sample` (values of the column).
    pub fn preview(&self, sample: &ArrayRef) -> CastPreview {
        let Ok(output) = self.convert(sample) else {
            return CastPreview {
                checked: sample.len(),
                failed: sample.len() - sample.null_count(),
                examples: Vec::new(),
            };
        };
        let failed = failures(sample, &output);
        let mut examples: Vec<String> = Vec::new();
        for &row in &failed {
            let text = text_at(sample, row);
            if !examples.contains(&text) {
                examples.push(text);
            }
            if examples.len() == 5 {
                break;
            }
        }
        CastPreview {
            checked: sample.len(),
            failed: failed.len(),
            examples,
        }
    }

    /// Converts values; ones that can't be converted become null.
    pub(crate) fn convert(&self, input: &ArrayRef) -> Result<ArrayRef> {
        let safe = ArrowCastOptions {
            safe: true,
            ..Default::default()
        };
        if !is_text(input.data_type()) {
            let output = cast_with_options(input, &self.to, &safe)?;
            let custom = self.options.decimal != '.' || self.options.thousands.is_some();
            if input.data_type().is_numeric() && is_text(&self.to) && custom {
                // Numbers written with the chosen separators.
                let strings = arrow::compute::cast(&output, &DataType::Utf8)?;
                let strings = strings
                    .as_any()
                    .downcast_ref::<StringArray>()
                    .ok_or_else(|| invalid!(ExpectedText))?;
                let formatted: StringArray = strings
                    .iter()
                    .map(|s| s.map(|s| self.format_number(s)))
                    .collect();
                return Ok(arrow::compute::cast(&formatted, &self.to)?);
            }
            return Ok(output);
        }
        let strings = arrow::compute::cast(input, &DataType::Utf8)?;
        let strings = strings
            .as_any()
            .downcast_ref::<StringArray>()
            .ok_or_else(|| invalid!(ExpectedText))?;
        if self.to.is_nested() {
            return parse_json_column(strings, &self.to);
        }
        let numeric = self.to.is_numeric();
        if let (Some(format), true) = (
            &self.options.format,
            matches!(self.to, DataType::Date32 | DataType::Timestamp(..)),
        ) {
            return parse_dates(strings, format, &self.to);
        }
        // Values are trimmed, and numbers read with the options' separators;
        // text that needs neither is converted as it is.
        let separators =
            numeric && (self.options.decimal != '.' || self.options.thousands.is_some());
        let padded =
            |s: &str| s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace);
        if !separators && !strings.iter().flatten().any(padded) {
            return Ok(cast_with_options(strings, &self.to, &safe)?);
        }
        let mut builder =
            arrow::array::StringBuilder::with_capacity(strings.len(), strings.value_data().len());
        let mut buffer = String::new();
        for value in strings.iter() {
            match value {
                Some(s) if separators => {
                    buffer.clear();
                    self.clean_number(s.trim(), &mut buffer);
                    builder.append_value(&buffer);
                }
                Some(s) => builder.append_value(s.trim()),
                None => builder.append_null(),
            }
        }
        Ok(cast_with_options(&builder.finish(), &self.to, &safe)?)
    }

    /// `-1234567.5` → `-1.234.567,5` with a comma decimal and dot thousands.
    /// Scientific notation is left as is.
    fn format_number(&self, s: &str) -> String {
        if s.contains(['e', 'E']) || !s.chars().any(|c| c.is_ascii_digit()) {
            return s.to_owned();
        }
        let (sign, rest) = match s.strip_prefix('-') {
            Some(rest) => ("-", rest),
            None => ("", s),
        };
        let (int, frac) = match rest.split_once('.') {
            Some((int, frac)) => (int, Some(frac)),
            None => (rest, None),
        };
        let mut out = String::from(sign);
        for (i, c) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 {
                out.extend(self.options.thousands);
            }
            out.push(c);
        }
        if let Some(frac) = frac {
            out.push(self.options.decimal);
            out.push_str(frac);
        }
        out
    }

    fn clean_number(&self, s: &str, out: &mut String) {
        for c in s.chars() {
            if Some(c) == self.options.thousands
                || (self.options.thousands == Some(' ') && c == '\u{a0}')
            {
                continue;
            }
            out.push(if c == self.options.decimal { '.' } else { c });
        }
    }
}

/// Checks `casts` against `schema` and gives the fields that come out:
/// each column in its place, followed by its error column if it has one.
pub(crate) fn cast_fields(casts: &[Cast], schema: &Schema) -> Result<Vec<Field>> {
    let mut by_column = HashMap::new();
    for cast in casts {
        if by_column.insert(cast.column.as_str(), cast).is_some() {
            return Err(invalid!(ColumnTwice, column = cast.column));
        }
    }
    let taken: HashSet<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
    if let Some(cast) = casts.iter().find(|c| !taken.contains(c.column.as_str())) {
        return Err(invalid!(ColumnNotFound, column = cast.column));
    }
    let mut fields = Vec::with_capacity(schema.fields().len());
    for field in schema.fields() {
        let Some(cast) = by_column.get(field.name().as_str()) else {
            fields.push(field.as_ref().clone());
            continue;
        };
        cast.check(field.data_type())?;
        fields.push(Field::new(&cast.column, cast.to.clone(), true));
        if cast.options.on_error == OnError::ErrorColumn {
            let name = cast.error_column();
            if taken.contains(name.as_str()) {
                return Err(invalid!(ColumnExists, column = name));
            }
            fields.push(Field::new(name, DataType::Utf8, true));
        }
    }
    Ok(fields)
}

/// Converts `batch`'s columns; `schema` is that of [`cast_fields`].
pub(crate) fn cast_batch(
    casts: &[Cast],
    batch: &RecordBatch,
    schema: &Arc<Schema>,
) -> Result<RecordBatch> {
    let by_column: HashMap<&str, &Cast> = casts.iter().map(|c| (c.column.as_str(), c)).collect();
    let mut columns = Vec::with_capacity(schema.fields().len());
    for (field, column) in batch.schema().fields().iter().zip(batch.columns()) {
        match by_column.get(field.name().as_str()) {
            Some(cast) => {
                let (output, errors) = cast.run(column)?;
                columns.push(output);
                columns.extend(errors);
            }
            None => columns.push(column.clone()),
        }
    }
    let options = RecordBatchOptions::new().with_row_count(Some(batch.num_rows()));
    Ok(RecordBatch::try_new_with_options(
        schema.clone(),
        columns,
        &options,
    )?)
}

/// `casts`, with the values they don't convert null whatever they say.
pub(crate) fn as_null(casts: &[Cast]) -> Vec<Cast> {
    let mut casts = casts.to_vec();
    for cast in &mut casts {
        cast.options.on_error = OnError::Null;
    }
    casts
}

/// Tries `casts` on the first rows of a table, for a dialog to show: the
/// rows converted, with null for the values that don't fit, and how many of
/// those each cast has.
pub fn preview_casts(casts: &[Cast], sample: &RecordBatch) -> Result<(RecordBatch, Vec<u64>)> {
    let casts = as_null(casts);
    let schema = Arc::new(Schema::new(cast_fields(&casts, &sample.schema())?));
    let converted = cast_batch(&casts, sample, &schema)?;
    let failures = casts
        .iter()
        .map(|cast| {
            let i = schema.index_of(&cast.column)?;
            Ok(failures(sample.column(i), converted.column(i)).len() as u64)
        })
        .collect::<Result<_>>()?;
    Ok((converted, failures))
}

/// Reads JSON text as values of the nested type `to`; text that isn't valid
/// JSON for it becomes null.
fn parse_json_column(strings: &StringArray, to: &DataType) -> Result<ArrayRef> {
    let values: Vec<ArrayRef> = strings
        .iter()
        .map(|s| {
            let parsed = s.and_then(|s| crate::values::parse_value(Some(s), to).ok());
            parsed.unwrap_or_else(|| arrow::array::new_null_array(to, 1))
        })
        .collect();
    if values.is_empty() {
        return Ok(arrow::array::new_empty_array(to));
    }
    let refs: Vec<&dyn Array> = values.iter().map(|a| a.as_ref()).collect();
    Ok(arrow::compute::concat(&refs)?)
}

/// Rows where a value became null: the row's own, or one inside it.
fn failures(input: &ArrayRef, output: &ArrayRef) -> Vec<usize> {
    let inside = match (input.data_type(), output.data_type()) {
        (DataType::Struct(from), DataType::Struct(to)) => {
            let (input, output) = (input.as_struct(), output.as_struct());
            // Arrow pairs the fields by name, or in order if some differ.
            let named = to.iter().all(|f| from.find(f.name()).is_some());
            let mut rows = HashSet::new();
            for (i, field) in to.iter().enumerate() {
                let from = match named {
                    true => input.column_by_name(field.name()),
                    false => input.columns().get(i),
                };
                rows.extend(from.map_or(Vec::new(), |from| failures(from, output.column(i))));
            }
            rows
        }
        _ => match (Items::of(input), Items::of(output)) {
            (Some(from), Some(to)) => from.failures(&to),
            _ => HashSet::new(),
        },
    };
    (0..input.len())
        .filter(|i| input.is_valid(*i) && (output.is_null(*i) || inside.contains(i)))
        .collect()
}

/// The items of an array of lists or maps, and where each row's start and
/// end.
struct Items {
    values: ArrayRef,
    ends: Vec<(usize, usize)>,
}

impl Items {
    fn of(array: &ArrayRef) -> Option<Self> {
        fn ends<O: OffsetSizeTrait>(offsets: &[O]) -> Vec<(usize, usize)> {
            let pairs = offsets.windows(2);
            pairs.map(|w| (w[0].as_usize(), w[1].as_usize())).collect()
        }
        let (values, ends) = match array.data_type() {
            DataType::List(_) => {
                let list = array.as_list::<i32>();
                (list.values().clone(), ends(list.value_offsets()))
            }
            DataType::LargeList(_) => {
                let list = array.as_list::<i64>();
                (list.values().clone(), ends(list.value_offsets()))
            }
            DataType::FixedSizeList(_, size) => {
                let list = array.as_fixed_size_list();
                let size = usize::try_from(*size).unwrap_or(0);
                let ends = (0..list.len()).map(|i| (i * size, (i + 1) * size));
                (list.values().clone(), ends.collect())
            }
            DataType::Map(..) => {
                let map = array.as_map();
                let entries: ArrayRef = Arc::new(map.entries().clone());
                (entries, ends(map.value_offsets()))
            }
            _ => return None,
        };
        Some(Self { values, ends })
    }

    /// The rows with an item that became null in `output`.
    fn failures(&self, output: &Self) -> HashSet<usize> {
        let mut rows = HashSet::new();
        // Most casts leave the items where they are.
        if self.ends == output.ends {
            let failed = failures(&self.values, &output.values);
            for (row, &(start, end)) in self.ends.iter().enumerate() {
                let next = failed.partition_point(|&i| i < start);
                if failed.get(next).is_some_and(|&i| i < end) {
                    rows.insert(row);
                }
            }
            return rows;
        }
        for (row, (from, to)) in self.ends.iter().zip(&output.ends).enumerate() {
            let length = (from.1 - from.0).min(to.1 - to.0);
            let from = self.values.slice(from.0, length);
            if !failures(&from, &output.values.slice(to.0, length)).is_empty() {
                rows.insert(row);
            }
        }
        rows
    }
}

/// `array`'s values as text, nested ones as JSON.
fn as_text(array: &ArrayRef) -> Result<StringArray> {
    if array.data_type().is_nested() {
        return Ok(values_json(array)?.into_iter().collect());
    }
    Ok(arrow::compute::cast(array, &DataType::Utf8)?
        .as_string()
        .clone())
}

fn text_at(array: &ArrayRef, row: usize) -> String {
    as_text(&array.slice(row, 1))
        .ok()
        .filter(|text| text.is_valid(0))
        .map(|text| text.value(0).to_owned())
        .unwrap_or_default()
}

// Date and time formats: a subset of strftime.

/// Parts of a date and time read from text.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct DateTime {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    nanos: u32,
}

/// Month names read by `%b`/`%B`: English, Spanish, French, German,
/// Italian, Portuguese and Dutch, in lowercase.
const MONTHS: [&[&str]; 12] = [
    &[
        "january", "enero", "janvier", "januar", "gennaio", "janeiro", "januari",
    ],
    &[
        "february",
        "febrero",
        "février",
        "fevrier",
        "februar",
        "febbraio",
        "fevereiro",
        "februari",
    ],
    &[
        "march", "marzo", "mars", "märz", "marz", "março", "marco", "maart",
    ],
    &["april", "abril", "avril", "aprile"],
    &["may", "mayo", "mai", "maggio", "maio", "mei"],
    &["june", "junio", "juin", "juni", "giugno", "junho"],
    &["july", "julio", "juillet", "juli", "luglio", "julho"],
    &["august", "agosto", "août", "aout", "augustus"],
    &[
        "september",
        "septiembre",
        "setiembre",
        "septembre",
        "settembre",
        "setembro",
    ],
    &[
        "october", "octubre", "octobre", "oktober", "ottobre", "outubro",
    ],
    &["november", "noviembre", "novembre", "novembro"],
    &[
        "december",
        "diciembre",
        "décembre",
        "decembre",
        "dezember",
        "dicembre",
        "dezembro",
    ],
];

/// Reads a month name at the start of `text` (lowercase): a full name, or
/// (with `abbreviated`) its first three letters, optionally followed by a
/// dot. Returns the month (1-12) and the length read in bytes.
fn month_name(text: &str, abbreviated: bool) -> Option<(u32, usize)> {
    // The longest full name wins ("marzo" over "mar").
    let full = MONTHS
        .iter()
        .enumerate()
        .flat_map(|(i, names)| names.iter().map(move |n| (i, *n)))
        .filter(|(_, name)| text.starts_with(name))
        .max_by_key(|(_, name)| name.len());
    if let Some((i, name)) = full {
        return Some((i as u32 + 1, name.len()));
    }
    if !abbreviated {
        return None;
    }
    let prefix: String = text.chars().take(3).collect();
    if prefix.chars().count() < 3 {
        return None;
    }
    // Abbreviations shared by different months ("jui": juin, juillet) don't
    // count.
    let months: Vec<usize> = MONTHS
        .iter()
        .enumerate()
        .filter(|(_, names)| names.iter().any(|n| n.starts_with(&prefix)))
        .map(|(i, _)| i)
        .collect();
    let [month] = months[..] else {
        return None;
    };
    let mut len = prefix.len();
    if text[len..].starts_with('.') {
        len += 1;
    }
    Some((month as u32 + 1, len))
}

pub(crate) fn check_format(format: &str) -> Result<()> {
    let mut chars = format.chars();
    let mut has_code = false;
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        match chars.next() {
            Some('Y' | 'y' | 'm' | 'd' | 'b' | 'B' | 'H' | 'I' | 'p' | 'M' | 'S' | 'f') => {
                has_code = true;
            }
            Some('%') => {}
            Some(other) => return Err(invalid!(FormatUnknownCode, code = other)),
            None => return Err(invalid!(FormatEndsWithPercent)),
        }
    }
    if !has_code {
        return Err(invalid!(FormatNoCodes));
    }
    Ok(())
}

/// Reads up to `max` digits.
fn digits(s: &mut &str, max: usize) -> Option<(u64, usize)> {
    let n = s.bytes().take(max).take_while(u8::is_ascii_digit).count();
    if n == 0 {
        return None;
    }
    let value = s[..n].parse().ok()?;
    *s = &s[n..];
    Some((value, n))
}

fn parse_datetime(text: &str, format: &str) -> Option<DateTime> {
    let mut s = text.trim();
    let mut dt = DateTime {
        year: 1970,
        month: 1,
        day: 1,
        ..DateTime::default()
    };
    let mut pm = None;
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            if c.is_whitespace() {
                s = s.trim_start();
                continue;
            }
            s = s.strip_prefix(c)?;
            continue;
        }
        match chars.next()? {
            'Y' => {
                let negative = s.starts_with('-');
                if negative {
                    s = &s[1..];
                }
                let year = digits(&mut s, 6)?.0 as i64;
                dt.year = if negative { -year } else { year };
            }
            'y' => {
                let year = digits(&mut s, 2)?.0 as i64;
                dt.year = if year < 70 { 2000 + year } else { 1900 + year };
            }
            'm' => dt.month = digits(&mut s, 2)?.0 as u32,
            'd' => dt.day = digits(&mut s, 2)?.0 as u32,
            'H' | 'I' => dt.hour = digits(&mut s, 2)?.0 as u32,
            'M' => dt.minute = digits(&mut s, 2)?.0 as u32,
            'S' => dt.second = digits(&mut s, 2)?.0 as u32,
            'f' => {
                let (value, n) = digits(&mut s, 9)?;
                dt.nanos = (value * 10u64.pow(9 - n as u32)) as u32;
            }
            code @ ('b' | 'B') => {
                let lower = s.to_lowercase();
                // Lowercasing can change byte lengths; only accept text
                // where it doesn't.
                if lower.len() != s.len() {
                    return None;
                }
                let (month, len) = month_name(&lower, code == 'b')?;
                dt.month = month;
                s = s.get(len..)?;
            }
            'p' => {
                let lower = s.get(..2)?.to_lowercase();
                pm = Some(match lower.as_str() {
                    "am" => false,
                    "pm" => true,
                    _ => return None,
                });
                s = &s[2..];
            }
            '%' => s = s.strip_prefix('%')?,
            _ => return None,
        }
    }
    if !s.is_empty() {
        return None;
    }
    if let Some(pm) = pm {
        if !(1..=12).contains(&dt.hour) {
            return None;
        }
        dt.hour = dt.hour % 12 + if pm { 12 } else { 0 };
    }
    let valid = (1..=12).contains(&dt.month)
        && dt.day >= 1
        && dt.day <= days_in_month(dt.year, dt.month)
        && dt.hour < 24
        && dt.minute < 60
        && dt.second < 60;
    valid.then_some(dt)
}

pub(crate) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (proleptic Gregorian).
pub(crate) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_dates(strings: &StringArray, format: &str, to: &DataType) -> Result<ArrayRef> {
    let parsed = strings
        .iter()
        .map(|s| s.and_then(|s| parse_datetime(s, format)));
    let nanos = |dt: DateTime| -> Option<i128> {
        let days = days_from_civil(dt.year, dt.month, dt.day) as i128;
        let seconds =
            days * 86_400 + (dt.hour as i128) * 3600 + (dt.minute as i128) * 60 + dt.second as i128;
        Some(seconds * 1_000_000_000 + dt.nanos as i128)
    };
    let scaled = |divisor: i128| {
        parsed
            .clone()
            .map(|dt| {
                dt.and_then(nanos)
                    .and_then(|n| i64::try_from(n / divisor).ok())
            })
            .collect::<Vec<_>>()
    };
    Ok(match to {
        DataType::Date32 => Arc::new(Date32Array::from_iter(parsed.clone().map(|dt| {
            dt.and_then(|dt| i32::try_from(days_from_civil(dt.year, dt.month, dt.day)).ok())
        }))),
        DataType::Timestamp(unit, tz) => {
            let array: ArrayRef = match unit {
                TimeUnit::Second => Arc::new(TimestampSecondArray::from(scaled(1_000_000_000))),
                TimeUnit::Millisecond => {
                    Arc::new(TimestampMillisecondArray::from(scaled(1_000_000)))
                }
                TimeUnit::Microsecond => Arc::new(TimestampMicrosecondArray::from(scaled(1_000))),
                TimeUnit::Nanosecond => Arc::new(TimestampNanosecondArray::from(scaled(1))),
            };
            // Attach the time zone, if any.
            arrow::compute::cast(&array, &DataType::Timestamp(*unit, tz.clone()))?
        }
        other => {
            return Err(invalid!(FormatNotForType, data_type = type_name(other)));
        }
    })
}

#[cfg(test)]
mod tests;
