//! Rounding, sizes and bounds of fixed decimals (decision 142), worked out
//! on their digits: `round(158.175, 2)` is 158.18.

use arrow::array::{Array, ArrayRef, ArrowNativeTypeOp, Float64Array, PrimitiveArray};
use arrow::datatypes::{ArrowNativeType, DataType, Decimal128Type, Decimal256Type, DecimalType};

use super::{Digits, finish, is_fixed, lossless_type, read, value_digits};
use crate::error::Result;
use crate::expr::types::decimals;
use crate::expr::{Expr, Kind};

/// Which way what is dropped goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::expr) enum Way {
    /// To the nearest, halves away from zero.
    Nearest,
    AwayFromZero,
    TowardsZero,
    Down,
    Up,
}

/// A function of a decimal that gives a decimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::expr) enum Op {
    /// To the digits after the point given in the second argument, or none.
    Places(Way),
    /// To the nearest multiple of the second argument.
    Multiple,
    /// To the significant figures given in the second argument.
    Figures,
    Abs,
    /// Between the second argument and the third.
    Clip,
}

/// [`Op`], with what is known of its arguments when they are constants.
#[derive(Debug, Clone)]
pub(in crate::expr) struct Exact {
    op: Op,
    constants: Vec<Option<Digits>>,
    /// The digits after the point to round to, when it isn't a column.
    places: Option<i64>,
}

impl Exact {
    pub(in crate::expr) fn new(op: Op, args: &[Expr]) -> Self {
        Exact {
            op,
            constants: args.iter().map(super::constant).collect(),
            places: match args.get(1) {
                None => Some(0),
                Some(places) => whole_constant(places),
            },
        }
    }

    /// The decimal type it gives; `None` when it is computed in floats.
    pub(in crate::expr) fn data_type(&self, args: &[DataType]) -> Option<DataType> {
        let x = &args[0];
        if !is_fixed(x) {
            return None;
        }
        let wide = matches!(x, DataType::Decimal256(..));
        let digits = Digits::of_type(x)?;
        // Rounding up can add a digit (9.99 to 10).
        let more = |whole: i16| whole.max(0) + 1;
        match self.op {
            Op::Abs => Some(x.clone()),
            Op::Clip => lossless_type(args.iter().zip(self.constants.iter().copied())),
            Op::Figures => Digits {
                whole: more(digits.whole),
                ..digits
            }
            .data_type(wide),
            Op::Multiple => {
                let multiple = self.constants[1].or_else(|| Digits::of_type(&args[1]))?;
                // Enough to divide them exactly.
                let both = lossless_type(args.iter().zip(self.constants.iter().copied()))?;
                Digits {
                    whole: more(digits.whole.max(multiple.whole)),
                    scale: multiple.scale,
                }
                .data_type(matches!(both, DataType::Decimal256(..)))
            }
            Op::Places(way) => match self.places {
                Some(places) if places >= i64::from(digits.scale) => Some(x.clone()),
                Some(places) => {
                    // Tens, hundreds…: up to that many digits.
                    let tens = (-places).clamp(0, i64::from(Decimal256Type::MAX_PRECISION)) as i16;
                    Digits {
                        whole: match way {
                            Way::TowardsZero => digits.whole.max(1),
                            _ => more(digits.whole.max(tens)),
                        },
                        scale: places.max(0) as i16,
                    }
                    .data_type(wide)
                }
                // Each row to its own: any number of digits.
                None => super::widest(digits, wide),
            },
        }
    }

    /// Its values as the decimal type `t` ([`Self::data_type`]); one that
    /// doesn't fit is null.
    pub(in crate::expr) fn eval(&self, args: &[ArrayRef], t: &DataType) -> Result<ArrayRef> {
        match t {
            DataType::Decimal256(p, s) => self.eval_as::<Decimal256Type>(args, *p, *s),
            DataType::Decimal128(p, s) => self.eval_as::<Decimal128Type>(args, *p, *s),
            _ => unreachable!("data_type gives a decimal type"),
        }
    }

    fn eval_as<T: DecimalType>(
        &self,
        args: &[ArrayRef],
        precision: u8,
        scale: i8,
    ) -> Result<ArrayRef> {
        let own = |i: usize| -> i16 {
            self.constants[i]
                .or_else(|| Digits::of_type(args[i].data_type()))
                .map_or(0, |d| d.scale)
        };
        let powers = powers::<T>();
        let result: PrimitiveArray<T> = match self.op {
            Op::Abs => {
                // Never the lowest 128 bits hold: it has too many digits.
                read::<T>(&args[0], scale)?.unary(absolute)
            }
            Op::Clip => {
                let [x, low, high] = [0, 1, 2].map(|i| read::<T>(&args[i], scale));
                let (x, low, high) = (x?, low?, high?);
                x.iter()
                    .zip(&low)
                    .zip(&high)
                    .map(|((x, low), high)| {
                        let (x, low, high) = (x?, low?, high?);
                        let x = if x.is_lt(low) { low } else { x };
                        Some(if x.is_gt(high) { high } else { x })
                    })
                    .collect()
            }
            Op::Multiple => {
                let common = own(0).max(own(1));
                let x = read::<T>(&args[0], common as i8)?;
                let step = read::<T>(&args[1], common as i8)?;
                let multiple = read::<T>(&args[1], scale)?;
                (0..x.len())
                    .map(|i| {
                        if x.is_null(i) || step.is_null(i) || step.value(i).is_zero() {
                            return None;
                        }
                        let times = divide(x.value(i), absolute(step.value(i)), Way::Nearest);
                        times.mul_checked(absolute(multiple.value(i))).ok()
                    })
                    .collect()
            }
            Op::Figures => {
                let x = read::<T>(&args[0], scale)?;
                let figures = decimals(&args[1])?;
                (0..x.len())
                    .map(|i| {
                        let v = x.is_valid(i).then(|| x.value(i))?;
                        let Some(figures) = number(&figures, i)? else {
                            return Some(v);
                        };
                        let digits = powers.partition_point(|p| p.is_le(absolute(v))) as i64;
                        drop_digits(v, digits - figures, &powers, Way::Nearest)
                    })
                    .collect()
            }
            Op::Places(way) => {
                let from = i64::from(own(0));
                let x = read::<T>(&args[0], from as i8)?;
                if let Some(places) = self.places {
                    // Digits dropped, then those left out of the type.
                    let (dropped, unused) = (from - places, from - i64::from(scale));
                    let step = powers.get(unused.max(0) as usize).copied();
                    x.iter()
                        .map(|v| {
                            let v = drop_digits(v?, dropped, &powers, way)?;
                            Some(v.div_wrapping(step?))
                        })
                        .collect()
                } else {
                    let places = decimals(&args[1])?;
                    (0..x.len())
                        .map(|i| {
                            let v = x.is_valid(i).then(|| x.value(i))?;
                            match number(&places, i)? {
                                Some(places) => drop_digits(v, from - places, &powers, way),
                                None => Some(v),
                            }
                        })
                        .collect()
                }
            }
        };
        finish(result, precision, scale)
    }
}

/// The whole number `expr` is, when it is a constant one.
fn whole_constant(expr: &Expr) -> Option<i64> {
    match &expr.0 {
        Kind::Formula(_, expr) => whole_constant(expr),
        Kind::Value(value) => {
            value_digits(value)?;
            Some(decimals(value).ok()?.value(0) as i64)
        }
        Kind::Call(function, args) if function.name() == "-" && args.len() == 1 => {
            whole_constant(&args[0])?.checked_neg()
        }
        _ => None,
    }
}

/// The digits asked for in row `i`: `None` if null, `Some(None)` if NaN or
/// infinite (nothing is rounded, as with floats).
fn number(values: &Float64Array, i: usize) -> Option<Option<i64>> {
    let v = values.is_valid(i).then(|| values.value(i))?;
    // Far past any decimal's digits, but safe to add to.
    Some(v.is_finite().then(|| v.clamp(-1000.0, 1000.0) as i64))
}

/// 1, 10, 100… up to the most digits `T` has.
fn powers<T: DecimalType>() -> Vec<T::Native> {
    let ten = T::Native::usize_as(10);
    let mut powers = vec![T::Native::ONE];
    for i in 0..usize::from(T::MAX_PRECISION) {
        powers.push(powers[i].mul_wrapping(ten));
    }
    powers
}

fn absolute<N: ArrowNativeTypeOp>(v: N) -> N {
    match v.is_lt(N::ZERO) {
        true => v.neg_wrapping(),
        false => v,
    }
}

/// `v` with its last `n` digits rounded to zeros; `None` when the result is
/// too large.
fn drop_digits<N: ArrowNativeTypeOp>(v: N, n: i64, powers: &[N], way: Way) -> Option<N> {
    if n <= 0 || v.is_zero() {
        return Some(v);
    }
    match powers.get(n as usize) {
        Some(&step) => divide(v, step, way).mul_checked(step).ok(),
        // More digits than it can have: zero, or past the largest.
        None => match way {
            Way::Nearest | Way::TowardsZero => Some(N::ZERO),
            Way::Down if v.is_gt(N::ZERO) => Some(N::ZERO),
            Way::Up if v.is_lt(N::ZERO) => Some(N::ZERO),
            _ => None,
        },
    }
}

/// `v / step` (above zero) as a whole number.
fn divide<N: ArrowNativeTypeOp>(v: N, step: N, way: Way) -> N {
    let (whole, rest) = (v.div_wrapping(step), v.mod_wrapping(step));
    if rest.is_zero() {
        return whole;
    }
    let negative = rest.is_lt(N::ZERO);
    let further = match way {
        // Not `2 * rest >= step`, which may not fit.
        Way::Nearest => absolute(rest).is_ge(step.sub_wrapping(absolute(rest))),
        Way::AwayFromZero => true,
        Way::TowardsZero => false,
        Way::Down => negative,
        Way::Up => !negative,
    };
    match (further, negative) {
        (false, _) => whole,
        (true, false) => whole.add_wrapping(N::ONE),
        (true, true) => whole.sub_wrapping(N::ONE),
    }
}
