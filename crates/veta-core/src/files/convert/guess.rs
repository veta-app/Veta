//! What a column's values really are, where arrow's guess loses something:
//! whole numbers too large for `int64` (it reads them as floats, dropping
//! digits), and dates and times in JSON (it keeps them as text). (#325)

use arrow::array::timezone::Tz;
use arrow::compute::kernels::cast_utils::{Parser, string_to_datetime};
use arrow::datatypes::{DataType, Date32Type, Field, Fields, TimeUnit};
use serde_json::value::RawValue;

/// Whole numbers seen, and whether anything else was.
#[derive(Debug, Default)]
pub(crate) struct Wholes {
    seen: bool,
    other: bool,
    negative: bool,
    /// One doesn't fit `int64`; one doesn't fit `uint64` either.
    large: bool,
    larger: bool,
    /// Digits of the longest.
    digits: usize,
}

impl Wholes {
    pub(crate) fn add(&mut self, text: &str) {
        let digits = text.strip_prefix('-').unwrap_or(text);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            self.other = true;
            return;
        }
        self.seen = true;
        self.negative |= digits.len() < text.len();
        self.digits = self.digits.max(digits.trim_start_matches('0').len());
        if text.parse::<i64>().is_err() {
            self.large = true;
            self.larger |= text.parse::<u64>().is_err();
        }
    }

    /// The type that keeps every digit of whole numbers past `int64`;
    /// `None` when they fit it, aren't all whole or have over 38 digits.
    pub(crate) fn large_type(&self) -> Option<DataType> {
        if !self.seen || self.other || !self.large || self.digits > 38 {
            return None;
        }
        Some(match self.negative || self.larger {
            true => DataType::Decimal128(38, 0),
            false => DataType::UInt64,
        })
    }
}

/// Dates and times seen in texts, and whether any other text was.
#[derive(Debug, Default)]
struct Times {
    dates: bool,
    /// With a time of day: without an offset from UTC, and with one.
    local: bool,
    offset: bool,
    other: bool,
    /// Digits of the second's fraction.
    fraction: usize,
    /// One is outside the years nanoseconds reach.
    far: bool,
}

impl Times {
    /// Whether some times have an offset from UTC and others don't: they
    /// can't be put in one column of times.
    fn mixed(&self) -> bool {
        self.offset && (self.local || self.dates)
    }

    /// ISO 8601 only, as CSV import guesses: `2026-03-29`, or with a time
    /// (`2026-03-29T01:30:00.5+01:00`, or a space for the `T`).
    fn add(&mut self, text: &str) {
        if self.other {
            return;
        }
        let bytes = text.as_bytes();
        let like = |shape: &str| {
            bytes.len() >= shape.len()
                && shape.bytes().zip(bytes).all(|(s, &b)| match s {
                    b'0' => b.is_ascii_digit(),
                    b'T' => b == b'T' || b == b' ',
                    s => s == b,
                })
        };
        if bytes.len() == 10 && like("0000-00-00") && Date32Type::parse(text).is_some() {
            self.dates = true;
            return;
        }
        let time = like("0000-00-00T00:00:00")
            .then(|| string_to_datetime(&utc(), text).ok())
            .flatten();
        let Some(time) = time else {
            self.other = true;
            return;
        };
        let rest = &text[19..];
        let digits = rest.strip_prefix('.').map_or(0, |fraction| {
            fraction.bytes().take_while(u8::is_ascii_digit).count()
        });
        self.fraction = self.fraction.max(digits);
        match rest.len() > digits + usize::from(digits > 0) {
            true => self.offset = true,
            false => self.local = true,
        }
        self.far |= time.timestamp_nanos_opt().is_none();
    }

    /// The type for them, when every text is one: times with an offset are
    /// in UTC; mixed with others they stay text, as nothing says when the
    /// others were.
    fn data_type(&self) -> Option<DataType> {
        if self.other {
            return None;
        }
        let unit = match self.fraction {
            0 => TimeUnit::Second,
            1..=3 => TimeUnit::Millisecond,
            4..=6 => TimeUnit::Microsecond,
            7..=9 if !self.far => TimeUnit::Nanosecond,
            _ => return None,
        };
        match (self.dates, self.local, self.offset) {
            (_, true, false) => Some(DataType::Timestamp(unit, None)),
            (false, false, true) => Some(DataType::Timestamp(unit, Some("UTC".into()))),
            (true, false, false) => Some(DataType::Date32),
            _ => None,
        }
    }
}

/// The type of a CSV column whose texts arrow or [`Cast::guess`] took for
/// times (`guessed`): in UTC when they have an offset from it, text when
/// only some do, `None` when it stays as guessed (#371).
///
/// [`Cast::guess`]: crate::transforms::cast::Cast::guess
pub(crate) fn offset_type<'a>(
    guessed: &DataType,
    values: impl Iterator<Item = &'a str>,
) -> Option<DataType> {
    let DataType::Timestamp(unit, None) = guessed else {
        return None;
    };
    let mut times = Times::default();
    for value in values {
        // One odd value doesn't hide the others' offsets.
        let mut one = Times::default();
        one.add(value.trim());
        times.dates |= one.dates;
        times.local |= one.local;
        times.offset |= one.offset;
    }
    match times.mixed() {
        true => Some(DataType::Utf8),
        false => times
            .offset
            .then(|| DataType::Timestamp(*unit, Some("UTC".into()))),
    }
}

fn utc() -> Tz {
    static UTC: std::sync::LazyLock<Tz> = std::sync::LazyLock::new(|| {
        "UTC"
            .parse()
            .unwrap_or_else(|_| unreachable!("a time zone"))
    });
    *UTC
}

/// What the values at one place of a JSON file's objects are.
#[derive(Debug, Default)]
pub(super) struct Seen {
    numbers: Wholes,
    texts: Times,
    has_text: bool,
    /// An object's keys, in the order they first appear.
    pub(super) fields: Vec<(String, Seen)>,
    /// A list's items.
    items: Option<Box<Seen>>,
}

impl Seen {
    /// Adds one value, as written in the file.
    pub(super) fn add(&mut self, json: &RawValue) -> serde_json::Result<()> {
        let text = json.get();
        match text.as_bytes().first() {
            Some(b'{') => {
                let object: Object = serde_json::from_str(text)?;
                for (i, (key, value)) in object.0.into_iter().enumerate() {
                    // Keys mostly come in the same order in every object.
                    let at = match self.fields.get(i) {
                        Some((name, _)) if *name == key => Some(i),
                        _ => self.fields.iter().position(|(name, _)| *name == key),
                    };
                    let at = at.unwrap_or_else(|| {
                        self.fields.push((key.into_owned(), Seen::default()));
                        self.fields.len() - 1
                    });
                    self.fields[at].1.add(value)?;
                }
            }
            Some(b'[') => {
                let values: Vec<&RawValue> = serde_json::from_str(text)?;
                let items = self.items.get_or_insert_default();
                for value in values {
                    items.add(value)?;
                }
            }
            Some(b'"') => {
                self.has_text = true;
                // A date or time has nothing escaped.
                self.texts.add(&text[1..text.len() - 1]);
            }
            Some(b'-' | b'0'..=b'9') => self.numbers.add(text),
            // true, false, null.
            _ => {}
        }
        Ok(())
    }

    /// `guessed` (arrow's type for these values) with the types that keep
    /// what it would lose.
    pub(super) fn refine(&self, guessed: &DataType) -> DataType {
        let better = match guessed {
            DataType::Float64 => self.numbers.large_type(),
            // Numbers among texts are read as text.
            DataType::Utf8 if self.has_text && !self.numbers.seen && !self.numbers.other => {
                self.texts.data_type()
            }
            DataType::Struct(fields) => Some(DataType::Struct(
                fields
                    .iter()
                    .map(|f| self.refine_field(f))
                    .collect::<Fields>(),
            )),
            DataType::List(item) => self.items.as_ref().map(|seen| {
                let refined = seen.refine(item.data_type());
                DataType::List(std::sync::Arc::new(
                    item.as_ref().clone().with_data_type(refined),
                ))
            }),
            _ => None,
        };
        better.unwrap_or_else(|| guessed.clone())
    }

    /// `field` of an object, refined.
    pub(super) fn refine_field(&self, field: &Field) -> Field {
        match self.fields.iter().find(|(name, _)| name == field.name()) {
            Some((_, seen)) => {
                let refined = seen.refine(field.data_type());
                field.clone().with_data_type(refined)
            }
            None => field.clone(),
        }
    }
}

/// An object's keys and values, in order.
struct Object<'a>(Vec<(std::borrow::Cow<'a, str>, &'a RawValue)>);

impl<'de: 'a, 'a> serde::Deserialize<'de> for Object<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Pairs;

        impl<'de> serde::de::Visitor<'de> for Pairs {
            type Value = Object<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Object<'de>, A::Error> {
                let mut pairs = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    pairs.push(pair);
                }
                Ok(Object(pairs))
            }
        }

        d.deserialize_map(Pairs)
    }
}
