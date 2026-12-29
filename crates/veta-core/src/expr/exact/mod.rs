//! Exact arithmetic on fixed decimals (decision 137): `+ - *` of fixed
//! decimals, whole numbers and constants give a fixed decimal wide enough
//! for every result, and choosing between them (`fill_null`, `when`) keeps
//! all their digits. With a float among them the result is a float.
//! Rounding ([`round`]), minimums, maximums, sums and comparisons are exact
//! too (decision 142).

pub(super) mod round;

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, ArrowNativeTypeOp, AsArray, Decimal256Array, PrimitiveArray};
use arrow::compute::{sum_checked, try_binary};
use arrow::datatypes::{DataType, Decimal128Type, Decimal256Type, DecimalType, i256};

use super::types::{decimals, is_whole, to, whole};
use super::{Expr, Kind};
use crate::error::Result;

/// Digits a float holds exactly: a constant with more is a float.
const FLOAT_DIGITS: u8 = 15;
/// Digits left before the point, when the exact result needs more digits
/// than a decimal has; if fewer would be left, the result is a float.
const WHOLE_DIGITS: i16 = 18;

/// An operation that is exact on decimals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Add,
    Sub,
    Mul,
}

/// Digits before and after the decimal point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Digits {
    whole: i16,
    scale: i16,
}

impl Digits {
    fn of_decimal(precision: u8, scale: i8) -> Self {
        Digits {
            whole: i16::from(precision) - i16::from(scale),
            scale: i16::from(scale).max(0),
        }
    }

    /// The digits values of type `t` can have; `None` for floats and what
    /// isn't a number.
    fn of_type(t: &DataType) -> Option<Self> {
        let whole = match t {
            DataType::Decimal128(p, s) | DataType::Decimal256(p, s) => {
                return Some(Self::of_decimal(*p, *s));
            }
            DataType::Null => 1,
            DataType::Int8 | DataType::UInt8 => 3,
            DataType::Int16 | DataType::UInt16 => 5,
            DataType::Int32 | DataType::UInt32 => 10,
            DataType::Int64 => 19,
            DataType::UInt64 => 20,
            _ => return None,
        };
        Some(Digits { whole, scale: 0 })
    }

    fn total(self) -> i16 {
        self.whole + self.scale
    }

    /// Enough for either.
    fn either(self, other: Self) -> Self {
        Digits {
            whole: self.whole.max(other.whole),
            scale: self.scale.max(other.scale),
        }
    }

    /// Enough for every result of `op`.
    fn after(self, op: Op, other: Self) -> Self {
        match op {
            Op::Mul => Digits {
                whole: self.whole + other.whole,
                scale: self.scale + other.scale,
            },
            Op::Add | Op::Sub => {
                let either = self.either(other);
                Digits {
                    whole: either.whole + 1,
                    ..either
                }
            }
        }
    }

    /// The decimal type for them (`wide`: up to 76 digits instead of 38).
    /// When they don't all fit, those after the point are kept as long as
    /// [`WHOLE_DIGITS`] fit before it; otherwise `None`.
    fn data_type(self, wide: bool) -> Option<DataType> {
        let max = i16::from(match wide {
            true => Decimal256Type::MAX_PRECISION,
            false => Decimal128Type::MAX_PRECISION,
        });
        if self.total() > max && max - self.scale < self.whole.min(WHOLE_DIGITS) {
            return None;
        }
        let precision = u8::try_from(self.total().clamp(1, max)).ok()?;
        let scale = i8::try_from(self.scale).ok()?;
        Some(match wide {
            true => DataType::Decimal256(precision, scale),
            false => DataType::Decimal128(precision, scale),
        })
    }
}

/// The digits of `expr` when it is a constant number: as written (`0.95`
/// has two after the point), also negated or added, subtracted and
/// multiplied with others. `None` for a float of too many digits.
pub(super) fn constant(expr: &Expr) -> Option<Digits> {
    let digits = match &expr.0 {
        Kind::Formula(_, expr) => return constant(expr),
        Kind::Value(value) => return value_digits(value),
        Kind::Call(function, args) => match (function.name(), args.as_slice()) {
            ("-", [a]) => return constant(a),
            ("+", [a, b]) => constant(a)?.after(Op::Add, constant(b)?),
            ("-", [a, b]) => constant(a)?.after(Op::Sub, constant(b)?),
            ("*", [a, b]) => constant(a)?.after(Op::Mul, constant(b)?),
            _ => return None,
        },
        _ => return None,
    };
    (digits.total() <= i16::from(FLOAT_DIGITS)).then_some(digits)
}

/// [`constant`]'s digits of `value` (an array of one value).
pub(super) fn value_digits(value: &ArrayRef) -> Option<Digits> {
    if value.is_null(0) {
        return None;
    }
    if is_whole(value.data_type()) {
        let whole = whole(value).ok()?;
        return whole.is_valid(0).then(|| Digits {
            whole: whole.value(0).unsigned_abs().to_string().len() as i16,
            scale: 0,
        });
    }
    if !value.data_type().is_floating() {
        return None;
    }
    let value = decimals(value).ok()?.value(0);
    if !value.is_finite() {
        return None;
    }
    // The fewest digits that read back as the same number.
    let text = value.abs().to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let digits = Digits {
        whole: whole.trim_start_matches('0').len() as i16,
        scale: fraction.len() as i16,
    };
    (digits.total() <= i16::from(FLOAT_DIGITS)).then_some(digits)
}

/// Enough digits for each of `values` that isn't null, all constants;
/// `None` if one has too many.
pub(super) fn values_digits(values: &ArrayRef) -> Option<Digits> {
    if !values.data_type().is_floating() {
        return None;
    }
    let mut digits: Option<Digits> = None;
    for i in (0..values.len()).filter(|&i| values.is_valid(i)) {
        let more = value_digits(&values.slice(i, 1))?;
        digits = Some(digits.map_or(more, |d| d.either(more)));
    }
    digits
}

pub(super) fn is_fixed(t: &DataType) -> bool {
    matches!(t, DataType::Decimal128(..) | DataType::Decimal256(..))
}

/// The digits of each argument, from its type or, for a constant, its
/// value. `None` unless one is a fixed decimal and none is a float.
fn all_digits<'a>(
    args: impl Iterator<Item = (&'a DataType, Option<Digits>)> + Clone,
) -> Option<Vec<Digits>> {
    if !args.clone().any(|(t, _)| is_fixed(t)) {
        return None;
    }
    args.map(|(t, constant)| constant.or_else(|| Digits::of_type(t)))
        .collect()
}

/// The decimal type of `a op b`, or `None` when it isn't computed as one.
pub(super) fn arith_type(
    op: Op,
    args: [&DataType; 2],
    constants: [Option<Digits>; 2],
) -> Option<DataType> {
    let digits = all_digits(args.into_iter().zip(constants))?;
    let wide = args.iter().any(|t| matches!(t, DataType::Decimal256(..)));
    digits[0].after(op, digits[1]).data_type(wide)
}

/// The decimal type that holds every one of `args` exactly, or `None` when
/// they aren't all exact numbers with a fixed decimal among them.
pub(super) fn common_type<'a>(
    args: impl Iterator<Item = (&'a DataType, Option<Digits>)> + Clone,
) -> Option<DataType> {
    let digits = all_digits(args.clone())?;
    let wide = args
        .clone()
        .any(|(t, _)| matches!(t, DataType::Decimal256(..)));
    digits.into_iter().reduce(Digits::either)?.data_type(wide)
}

/// [`common_type`] that is never too narrow for a value, to compare or
/// choose without losing any: 76 digits when 38 aren't enough, `None` past
/// that.
pub(super) fn lossless_type<'a>(
    args: impl Iterator<Item = (&'a DataType, Option<Digits>)> + Clone,
) -> Option<DataType> {
    let digits = all_digits(args.clone())?
        .into_iter()
        .reduce(Digits::either)?;
    let wide = args
        .clone()
        .any(|(t, _)| matches!(t, DataType::Decimal256(..)))
        || digits.total() > i16::from(Decimal128Type::MAX_PRECISION);
    match digits.total() <= i16::from(Decimal256Type::MAX_PRECISION) {
        true => digits.data_type(wide),
        false => None,
    }
}

/// The decimal type of a sum of values of `args` types: the most digits,
/// as there may be any number of them.
pub(super) fn sum_type<'a>(
    args: impl Iterator<Item = (&'a DataType, Option<Digits>)> + Clone,
) -> Option<DataType> {
    let t = lossless_type(args)?;
    widest(Digits::of_type(&t)?, matches!(t, DataType::Decimal256(..)))
}

/// The decimal type with `digits`' scale and the most digits.
fn widest(digits: Digits, wide: bool) -> Option<DataType> {
    let scale = i8::try_from(digits.scale).ok()?;
    Some(match wide {
        true => DataType::Decimal256(Decimal256Type::MAX_PRECISION, scale),
        false => DataType::Decimal128(Decimal128Type::MAX_PRECISION, scale),
    })
}

/// `x` as decimals of `scale` digits after the point and the most digits.
fn read<T: DecimalType>(x: &ArrayRef, scale: i8) -> Result<PrimitiveArray<T>> {
    let x = to(x, &T::TYPE_CONSTRUCTOR(T::MAX_PRECISION, scale))?;
    Ok(x.as_primitive::<T>().clone())
}

/// `values` as decimals of `precision` and `scale`; one of too many digits
/// is null.
fn finish<T: DecimalType>(values: PrimitiveArray<T>, precision: u8, scale: i8) -> Result<ArrayRef> {
    let values = match precision == T::MAX_PRECISION {
        // The only width a result may not fit.
        true => values.null_if_overflow_precision(precision),
        false => values,
    };
    Ok(Arc::new(values.with_precision_and_scale(precision, scale)?))
}

fn scale_of(t: &DataType) -> i8 {
    match t {
        DataType::Decimal128(_, s) | DataType::Decimal256(_, s) => *s,
        _ => 0,
    }
}

/// `x`'s values in 256 bits at the scale of the decimal type `t`, for
/// statistics.
pub(super) fn wide(x: &ArrayRef, t: &DataType) -> Result<Decimal256Array> {
    read::<Decimal256Type>(x, scale_of(t))
}

/// [`wide`] values as the decimal type `t`; one that doesn't fit is null.
pub(super) fn narrow(values: Decimal256Array, t: &DataType) -> Result<ArrayRef> {
    let values = finish(values, Decimal256Type::MAX_PRECISION, scale_of(t))?;
    to(&values, t)
}

/// The sum of `x`'s values at the scale of the decimal type `t`; `None`
/// when it is too large.
pub(super) fn sum(x: &ArrayRef, t: &DataType) -> Result<Option<i256>> {
    if let DataType::Decimal128(_, scale) = t
        && let Ok(sum) = sum_checked(&read::<Decimal128Type>(x, *scale)?)
    {
        return Ok(Some(i256::from_i128(sum.unwrap_or(0))));
    }
    Ok(sum_checked(&wide(x, t)?)
        .ok()
        .map(|sum| sum.unwrap_or(i256::ZERO)))
}

/// `a op b` as the decimal type `t` ([`arith_type`]); a result that doesn't
/// fit is null.
pub(super) fn arith(
    op: Op,
    a: &ArrayRef,
    b: &ArrayRef,
    constants: [Option<Digits>; 2],
    t: &DataType,
) -> Result<ArrayRef> {
    match t {
        DataType::Decimal256(p, s) => arith_as::<Decimal256Type>(op, a, b, constants, *p, *s),
        DataType::Decimal128(p, s) => arith_as::<Decimal128Type>(op, a, b, constants, *p, *s),
        _ => unreachable!("arith_type gives a decimal type"),
    }
}

fn arith_as<T: DecimalType>(
    op: Op,
    a: &ArrayRef,
    b: &ArrayRef,
    constants: [Option<Digits>; 2],
    precision: u8,
    scale: i8,
) -> Result<ArrayRef> {
    // Multiplied, each keeps its scale; added, both take the result's.
    let read = |x: &ArrayRef, constant: Option<Digits>| -> Result<PrimitiveArray<T>> {
        let own = constant.or_else(|| Digits::of_type(x.data_type()));
        let at = match (op, own) {
            (Op::Mul, Some(digits)) => digits.scale as i8,
            _ => scale,
        };
        self::read::<T>(x, at)
    };
    let (a, b) = (read(a, constants[0])?, read(b, constants[1])?);
    let f = match op {
        Op::Add => <T::Native as ArrowNativeTypeOp>::add_checked,
        Op::Sub => <T::Native as ArrowNativeTypeOp>::sub_checked,
        Op::Mul => <T::Native as ArrowNativeTypeOp>::mul_checked,
    };
    let result: PrimitiveArray<T> = match try_binary(&a, &b, f) {
        Ok(result) => result,
        // Row by row, an overflow is null.
        Err(_) => a.iter().zip(&b).map(|(a, b)| f(a?, b?).ok()).collect(),
    };
    finish(result, precision, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::lit;

    #[test]
    fn constants_have_the_digits_written() {
        let digits = |e: Expr| constant(&e).map(|d| (d.whole, d.scale));
        assert_eq!(digits(lit(1)), Some((1, 0)));
        assert_eq!(digits(lit(-120)), Some((3, 0)));
        assert_eq!(digits(lit(0.95)), Some((0, 2)));
        assert_eq!(digits(lit(1.0)), Some((1, 0)));
        assert_eq!(digits(-lit(1.5)), Some((1, 1)));
        assert_eq!(digits(1 + lit(0.21)), Some((2, 2)));
        assert_eq!(digits(lit(std::f64::consts::PI)), None);
        assert_eq!(digits(lit(1) / lit(3)), None);
        assert_eq!(digits(lit("1")), None);
    }

    #[test]
    fn types_hold_every_result() {
        use DataType::*;
        let price = Decimal128(8, 2);
        let of = |op, a: &DataType, b: &DataType| arith_type(op, [a, b], [None, None]);
        assert_eq!(of(Op::Add, &price, &price), Some(Decimal128(9, 2)));
        assert_eq!(of(Op::Mul, &Int64, &price), Some(Decimal128(27, 2)));
        assert_eq!(
            of(Op::Sub, &price, &Decimal128(10, 5)),
            Some(Decimal128(12, 5))
        );
        assert_eq!(
            of(Op::Mul, &price, &Decimal256(40, 2)),
            Some(Decimal256(48, 4))
        );
        // Only with a fixed decimal, and no float.
        assert_eq!(of(Op::Mul, &Int64, &Int64), None);
        assert_eq!(of(Op::Mul, &price, &Float64), None);
        // All 38 digits: enough before the point, or a float.
        let (money, fine) = (Decimal128(38, 9), Decimal128(38, 18));
        assert_eq!(of(Op::Mul, &money, &money), Some(Decimal128(38, 18)));
        assert_eq!(of(Op::Mul, &fine, &fine), None);
    }
}
