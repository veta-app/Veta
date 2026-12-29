//! Arithmetic: `+ - * / %` and unary `-` on expressions (decision 77).
//!
//! Whole numbers give whole numbers; `+ - *` with a fixed decimal give an
//! exact fixed decimal ([`super::exact`]), with a float a float; `/` always
//! gives a float. `%` floors: the remainder takes the divisor's sign
//! (−7 % 2 = 1). Overflow and whole-number division by zero give null;
//! floats follow IEEE 754 (infinity, NaN). `+` and `-` also move dates and
//! times by durations ([`super::date`]).

use std::ops;
use std::sync::Arc;

use arrow::array::{ArrayRef, Float64Array, Int64Array};
use arrow::compute::kernels::numeric;
use arrow::compute::{binary, unary};
use arrow::datatypes::{DataType, Float64Type, Int64Type};

use super::exact::{self, Digits};
use super::types::{decimals, is_decimal, is_number, needs_number, number_type, whole};
use super::{Eval, Expr, Function};
use crate::display::type_name;
use crate::error::{Result, invalid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl Op {
    /// The operation, when it is exact on fixed decimals.
    fn exact(self) -> Option<exact::Op> {
        match self {
            Op::Add => Some(exact::Op::Add),
            Op::Sub => Some(exact::Op::Sub),
            Op::Mul => Some(exact::Op::Mul),
            Op::Div | Op::Rem => None,
        }
    }
}

/// `a op b`.
#[derive(Debug)]
struct Arith {
    op: Op,
    /// The digits of `a` and `b` when they are constants.
    constants: [Option<Digits>; 2],
}

impl Arith {
    fn call(op: Op, a: Expr, b: Expr) -> Expr {
        let constants = [exact::constant(&a), exact::constant(&b)];
        Expr::call(Arith { op, constants }, vec![a, b])
    }

    /// The fixed decimal type `a op b` is computed as, if it is.
    fn exact_type(&self, a: &DataType, b: &DataType) -> Option<DataType> {
        exact::arith_type(self.op.exact()?, [a, b], self.constants)
    }
}

impl Function for Arith {
    fn formula(&self, args: &[String]) -> Option<String> {
        Some(super::formula::infix(self.name(), args))
    }

    fn name(&self) -> &str {
        match self.op {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Rem => "%",
        }
    }

    fn data_type(&self, args: &[DataType]) -> Result<DataType> {
        let (a, b) = (&args[0], &args[1]);
        let dated = matches!(self.op, Op::Add | Op::Sub)
            .then(|| super::date::arith_type(self.op == Op::Sub, a, b))
            .flatten();
        if let Some(t) = dated {
            return Ok(t);
        }
        if !is_number(a) || !is_number(b) {
            let (a, b) = (type_name(a), type_name(b));
            return Err(match self.op {
                Op::Div => invalid!(FormulaCantDivide, a = a, b = b),
                _ => invalid!(FormulaCantCalculate, a = a, b = b),
            });
        }
        Ok(match self.op {
            Op::Div => DataType::Float64,
            _ => self.exact_type(a, b).unwrap_or_else(|| number_type(a, b)),
        })
    }

    fn eval(&self, args: &[ArrayRef], at: &Eval) -> Result<ArrayRef> {
        let (a, b) = (&args[0], &args[1]);
        let types = [a.data_type().clone(), b.data_type().clone()];
        if !is_number(&types[0]) || !is_number(&types[1]) {
            // Dates, times and durations (the types were checked when planned).
            let t = self.data_type(&types)?;
            let result = super::date::arith(self.op == Op::Sub, a, b, &t)?;
            at.check(self.name(), args, &result)?;
            return Ok(result);
        }
        if let Some(op) = self.op.exact()
            && let Some(t) = self.exact_type(&types[0], &types[1])
        {
            let result = exact::arith(op, a, b, self.constants, &t)?;
            at.check(self.name(), args, &result)?;
            return Ok(result);
        }
        let decimal = self.op == Op::Div || is_decimal(a.data_type()) || is_decimal(b.data_type());
        let result: ArrayRef = if decimal {
            let (a, b) = (decimals(a)?, decimals(b)?);
            let result: Float64Array = match self.op {
                Op::Add => binary(&a, &b, |a, b| a + b)?,
                Op::Sub => binary(&a, &b, |a, b| a - b)?,
                Op::Mul => binary(&a, &b, |a, b| a * b)?,
                Op::Div => binary(&a, &b, |a, b| a / b)?,
                Op::Rem => binary(&a, &b, floor_rem)?,
            };
            Arc::new(result)
        } else {
            let (a, b) = (whole(a)?, whole(b)?);
            let checked = match self.op {
                Op::Add => Some(numeric::add(&a, &b)),
                Op::Sub => Some(numeric::sub(&a, &b)),
                Op::Mul => Some(numeric::mul(&a, &b)),
                Op::Div | Op::Rem => None,
            };
            match checked {
                // No overflow: arrow's kernel, all at once.
                Some(Ok(result)) => result,
                // Row by row, an overflow (or division by zero) is null.
                _ => {
                    let f = match self.op {
                        Op::Add => i64::checked_add,
                        Op::Sub => i64::checked_sub,
                        Op::Mul => i64::checked_mul,
                        _ => floor_rem_whole,
                    };
                    Arc::new(
                        a.iter()
                            .zip(b.iter())
                            .map(|(a, b)| f(a?, b?))
                            .collect::<Int64Array>(),
                    )
                }
            }
        };
        at.check(self.name(), args, &result)?;
        Ok(result)
    }
}

/// The remainder of `a / b` with `b`'s sign (floor division).
fn floor_rem(a: f64, b: f64) -> f64 {
    let r = a % b;
    match r != 0.0 && (r < 0.0) != (b < 0.0) {
        true => r + b,
        false => r,
    }
}

/// [`floor_rem`] for whole numbers; `None` when `b` is 0.
fn floor_rem_whole(a: i64, b: i64) -> Option<i64> {
    if b == 0 {
        return None;
    }
    let r = a.wrapping_rem(b);
    Some(match r != 0 && (r < 0) != (b < 0) {
        true => r + b,
        false => r,
    })
}

/// `-a`.
#[derive(Debug)]
struct Neg;

impl Function for Neg {
    fn formula(&self, args: &[String]) -> Option<String> {
        Some(format!("(-{})", args[0]))
    }

    fn name(&self) -> &str {
        "-"
    }

    fn data_type(&self, args: &[DataType]) -> Result<DataType> {
        match &args[0] {
            t @ (DataType::Decimal128(..) | DataType::Decimal256(..)) => Ok(t.clone()),
            t if is_number(t) => Ok(number_type(t, t)),
            t => Err(needs_number("-", t)),
        }
    }

    fn eval(&self, args: &[ArrayRef], at: &Eval) -> Result<ArrayRef> {
        let a = &args[0];
        let result: ArrayRef = match a.data_type() {
            DataType::Decimal128(..) | DataType::Decimal256(..) => numeric::neg(a)?,
            t if is_decimal(t) => Arc::new(unary::<_, _, Float64Type>(&decimals(a)?, |x: f64| -x)),
            _ => Arc::new(whole(a)?.unary_opt::<_, Int64Type>(i64::checked_neg)),
        };
        at.check(self.name(), args, &result)?;
        Ok(result)
    }
}

impl ops::Neg for Expr {
    type Output = Expr;

    fn neg(self) -> Expr {
        Expr::call(Neg, vec![self])
    }
}

/// `expr op value` and `value op expr`, for expressions and plain numbers.
macro_rules! operator {
    ($trait:ident, $method:ident, $op:expr) => {
        impl<T: Into<Expr>> ops::$trait<T> for Expr {
            type Output = Expr;

            fn $method(self, rhs: T) -> Expr {
                Arith::call($op, self, rhs.into())
            }
        }

        operator!(@number $trait, $method, $op, i32, i64, f64);
    };
    (@number $trait:ident, $method:ident, $op:expr, $($number:ty),*) => {
        $(
            impl ops::$trait<Expr> for $number {
                type Output = Expr;

                fn $method(self, rhs: Expr) -> Expr {
                    Arith::call($op, self.into(), rhs)
                }
            }
        )*
    };
}

operator!(Add, add, Op::Add);
operator!(Sub, sub, Op::Sub);
operator!(Mul, mul, Op::Mul);
operator!(Div, div, Op::Div);
operator!(Rem, rem, Op::Rem);
