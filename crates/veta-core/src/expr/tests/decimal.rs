//! Fixed decimals stay exact through `+ - *`, `fill_null` and `when`
//! (#306).

use arrow::array::{Decimal128Array, Decimal256Array, RecordBatchOptions};
use arrow::util::display::array_value_to_string;

use super::*;

/// price: 18.50, 0.10, null (decimal(8, 2)); qty: 9, 3, 1 (int64);
/// discount: 0.05, null, 0.00 (decimal(22, 2)); rate: 0.5 (float);
/// big: 38 nines, 1, 2 (decimal(38, 0)); wide: 1.5 (decimal256(50, 1)).
fn sales() -> RecordBatch {
    let decimal = |values: Vec<Option<i128>>, p, s| -> ArrayRef {
        Arc::new(
            Decimal128Array::from(values)
                .with_precision_and_scale(p, s)
                .unwrap(),
        )
    };
    let columns: Vec<(&str, ArrayRef)> = vec![
        ("price", decimal(vec![Some(1850), Some(10), None], 8, 2)),
        ("qty", Arc::new(Int64Array::from(vec![9, 3, 1]))),
        ("discount", decimal(vec![Some(5), None, Some(0)], 22, 2)),
        ("rate", Arc::new(Float64Array::from(vec![0.5; 3]))),
        (
            "big",
            decimal(vec![Some(10_i128.pow(38) - 1), Some(1), Some(2)], 38, 0),
        ),
        (
            "wide",
            Arc::new(
                Decimal256Array::from(vec![arrow::datatypes::i256::from(15); 3])
                    .with_precision_and_scale(50, 1)
                    .unwrap(),
            ),
        ),
    ];
    let fields: Vec<Field> = columns
        .iter()
        .map(|(name, c)| Field::new(*name, c.data_type().clone(), true))
        .collect();
    RecordBatch::try_new_with_options(
        Arc::new(Schema::new(fields)),
        columns.into_iter().map(|(_, c)| c).collect(),
        &RecordBatchOptions::new(),
    )
    .unwrap()
}

/// The type and the values as text (nulls empty).
fn result(expr: Expr) -> (DataType, Vec<String>) {
    let batch = sales();
    let planned = expr.data_type(&batch.schema()).unwrap();
    let values = expr.eval(&batch, 0, Invalid::Nan).unwrap();
    assert_eq!(values.data_type(), &planned, "{expr:?}");
    let text = (0..values.len())
        .map(|i| array_value_to_string(&values, i).unwrap())
        .collect();
    (planned, text)
}

#[test]
fn money_is_exact() {
    let total = |discount: Expr| col("qty") * col("price") * (1 - discount);
    assert_eq!(
        result(total(col("discount"))),
        (
            DataType::Decimal128(38, 4),
            vec!["158.1750".into(), String::new(), String::new()]
        )
    );
    // Filling and choosing keep it a decimal.
    let filled = result(total(col("discount").fill_null(0)));
    assert_eq!(filled.0, DataType::Decimal128(38, 4));
    assert_eq!(filled.1, ["158.1750", "0.3000", ""]);
    let chosen = when(col("qty").greater(5), col("price") * 0.95).otherwise(0);
    assert_eq!(
        result(chosen),
        (
            DataType::Decimal128(10, 4),
            vec!["17.5750".into(), "0.0000".into(), "0.0000".into()]
        )
    );
}

#[test]
fn constants_are_exact_as_written() {
    let first = |e: Expr| {
        let (t, values) = result(e);
        (t, values[0].clone())
    };
    let price = || col("price");
    let of = |p, s, v: &str| (DataType::Decimal128(p, s), v.to_owned());
    assert_eq!(first(price() * 1.21), of(11, 4, "22.3850"));
    assert_eq!(first(price() * (1 + lit(0.21))), of(12, 4, "22.3850"));
    assert_eq!(first(price() - 0.1), of(9, 2, "18.40"));
    assert_eq!(first(price() * -1), of(9, 2, "-18.50"));
    assert_eq!(first(-price()), of(8, 2, "-18.50"));
    // Floats and `/` give floats.
    assert_eq!(first(price() * col("rate")).0, DataType::Float64);
    assert_eq!(first(price() / 2), (DataType::Float64, "9.25".into()));
    assert_eq!(
        first(price() * std::f64::consts::PI).0,
        DataType::Float64,
        "too many digits to be exact"
    );
}

#[test]
fn what_does_not_fit_is_null() {
    let big = || col("big");
    assert_eq!(
        result(big() + 1),
        (
            DataType::Decimal128(38, 0),
            vec![String::new(), "2".into(), "3".into()]
        )
    );
    // Past what 128 bits hold, too.
    assert_eq!(result(big() * 10).1, ["", "10", "20"]);
    assert_eq!(result(big() * big()).1, ["", "1", "4"]);
    let failed = (big() + 1).eval(&sales(), 0, Invalid::Fail);
    assert_eq!(code(failed), ErrorCode::FormulaNoResult);
    // Wider decimals keep their width.
    let (t, values) = result(col("wide") * col("price"));
    assert_eq!(t, DataType::Decimal256(58, 3));
    assert_eq!(values[0], "27.750");
}

#[test]
fn decimal_results_compare_with_numbers() {
    let batch = sales();
    let total = || col("qty") * col("price") * 0.95;
    let is = |e: Expr| {
        let values = e.eval(&batch, 0, Invalid::Nan).unwrap();
        values.as_boolean().value(0)
    };
    assert!(is(total().equals(158.175)));
    assert!(is(total().greater(158)));
}

fn d(precision: u8, scale: i8) -> DataType {
    DataType::Decimal128(precision, scale)
}

/// amount: 158.175, -2.345, 0.999, null (decimal(9, 3)); n: 2, 0, -1, 1;
/// f: 0.5 (float); exact past 15 digits, id: 12345678901234567.01, ….02,
/// ….01, null (decimal(20, 2)); list: [0.10, 0.20] each (decimal(4, 2)).
fn amounts() -> RecordBatch {
    let decimal = |values: Vec<Option<i128>>, p, s| {
        Decimal128Array::from(values)
            .with_precision_and_scale(p, s)
            .unwrap()
    };
    let items = decimal([Some(10), Some(20)].repeat(4), 4, 2);
    let list = arrow::array::ListArray::new(
        Arc::new(Field::new("item", d(4, 2), true)),
        arrow::buffer::OffsetBuffer::from_lengths([2; 4]),
        Arc::new(items),
        None,
    );
    let id = 1_234_567_890_123_456_701;
    RecordBatch::try_from_iter([
        (
            "amount",
            Arc::new(decimal(
                vec![Some(158_175), Some(-2345), Some(999), None],
                9,
                3,
            )) as ArrayRef,
        ),
        ("n", Arc::new(Int64Array::from(vec![2, 0, -1, 1]))),
        ("f", Arc::new(Float64Array::from(vec![0.5; 4]))),
        (
            "id",
            Arc::new(decimal(vec![Some(id), Some(id + 1), Some(id), None], 20, 2)),
        ),
        ("list", Arc::new(list)),
    ])
    .unwrap()
}

/// The type and the values of `expr` over [`amounts`], as text joined with
/// spaces (nulls `-`), its whole-column operations included.
fn over(expr: Expr) -> (DataType, String) {
    let batch = amounts();
    let planned = expr.data_type(&batch.schema()).unwrap();
    let df = crate::DataFrame::from_batches(batch.schema(), vec![batch]).unwrap();
    let out = df.apply_formula("out", expr.clone(), Invalid::Nan).unwrap();
    let values = out.column("out").unwrap().values().unwrap();
    assert_eq!(values.data_type(), &planned, "{expr:?}");
    let text = (0..values.len())
        .map(|i| match values.is_null(i) {
            true => "-".into(),
            false => array_value_to_string(&values, i).unwrap(),
        })
        .collect::<Vec<_>>()
        .join(" ");
    (planned, text)
}

#[test]
fn rounding_is_exact() {
    use crate::expr::math::*;
    let is = |e: Expr, t: DataType, values: &str| {
        assert_eq!(over(e.clone()), (t, values.to_owned()), "{e:?}")
    };
    let x = || col("amount");
    is(round(x(), 2), d(9, 2), "158.18 -2.35 1.00 -");
    is(round(x(), 0), d(7, 0), "158 -2 1 -");
    is(round(x(), 3), d(9, 3), "158.175 -2.345 0.999 -");
    is(round(x(), -2), d(7, 0), "200 0 0 -");
    is(round(x(), -20), d(21, 0), "0 0 0 -");
    is(round_up(x(), 1), d(8, 1), "158.2 -2.4 1.0 -");
    is(round_down(x(), 1), d(7, 1), "158.1 -2.3 0.9 -");
    // The digits of each row.
    is(round(x(), col("n")), d(38, 3), "158.180 -2.000 0.000 -");
    is(floor(x()), d(7, 0), "158 -3 0 -");
    is(ceil(x()), d(7, 0), "159 -2 1 -");
    is(trunc(x()), d(6, 0), "158 -2 0 -");
    is(abs(x()), d(9, 3), "158.175 2.345 0.999 -");
    is(round_sig(x(), 2), d(10, 3), "160.000 -2.300 1.000 -");
    is(round_to(x(), 0.05), d(9, 2), "158.20 -2.35 1.00 -");
    is(round_to(x(), 0), d(7, 0), "- - - -");
    is(clip(x(), 0, 100.5), d(9, 3), "100.500 0.000 0.999 -");
    // A float among them: in floats.
    assert_eq!(over(clip(x(), 0, col("f"))).0, DataType::Float64);
    // Wider decimals, too.
    let wide = result(round(col("wide"), 0));
    assert_eq!(wide.0, DataType::Decimal256(50, 0));
    assert_eq!(wide.1, ["2", "2", "2"]);
}

#[test]
fn statistics_are_exact() {
    use crate::expr::stats::*;
    let is = |e: Expr, t: DataType, values: &str| {
        assert_eq!(over(e.clone()), (t, values.to_owned()), "{e:?}")
    };
    let x = || col("amount");
    is(sum([x(), lit(0.1)]), d(38, 3), "158.275 -2.245 1.099 0.100");
    is(max([x(), lit(1)]), d(9, 3), "158.175 1.000 1.000 1.000");
    is(min([x(), col("id")]), d(21, 3), "158.175 -2.345 0.999 -");
    is(sum(col("list")), d(38, 2), "0.30 0.30 0.30 0.30");
    is(max(col("list")), d(4, 2), "0.20 0.20 0.20 0.20");
    is(x().sum(), d(38, 3), "156.829 156.829 156.829 156.829");
    is(x().max(), d(9, 3), "158.175 158.175 158.175 158.175");
    is(cum_sum(x()), d(38, 3), "158.175 155.830 156.829 -");
    is(cum_min(x()), d(9, 3), "158.175 -2.345 -2.345 -");
    is(cum_max(x()), d(9, 3), "158.175 158.175 158.175 -");
    is(rolling_sum(x(), 2), d(38, 3), "- 155.830 -1.346 0.999");
    is(rolling_max(x(), 2), d(9, 3), "- 158.175 0.999 0.999");
    is(diff(x(), 1), d(10, 3), "- -160.520 3.344 -");
    assert_eq!(over(sum([x(), col("f")])).0, DataType::Float64);
    assert_eq!(over(mean([x(), lit(1)])).0, DataType::Float64);
    // Too large for 38 digits: null, as whole numbers past `int64`.
    assert_eq!(result(sum([col("big"), lit(1)])).1, ["", "2", "3"]);
}

#[test]
fn comparisons_are_exact() {
    use crate::expr::list;
    let is = |e: Expr, values: &str| {
        assert_eq!(
            over(e.clone()),
            (DataType::Boolean, values.to_owned()),
            "{e:?}"
        )
    };
    // They differ in the 18th digit, where floats are equal.
    let first = || lit("12345678901234567.01").cast(d(20, 2));
    is(col("id").equals(first()), "true false true -");
    is(col("id").greater(first()), "false true false -");
    is(col("id").is_in([1, 2]), "false false false -");
    is(col("amount").equals(158.175), "true false false -");
    is(col("amount").is_in([158.175, 0.999]), "true false true -");
    is(col("amount").between(0.9989, 0.9991), "false false true -");
    is(col("amount").greater(col("n")), "true false true -");
    is(col("amount").greater(col("f")), "true false true -");
    is(list::contains(col("list"), 0.2), "true true true true");
    // More digits than 38: 76.
    assert_eq!(over(list::of([col("amount"), col("id")])).0, {
        DataType::List(Arc::new(Field::new("item", d(21, 3), true)))
    });
    let big = result(col("big").greater(col("wide")));
    assert_eq!(big.1, ["true", "false", "true"]);
}

#[test]
fn fill_nan_keeps_decimals() {
    let filled = over(col("amount").fill_nan(0));
    assert_eq!(filled, (d(9, 3), "158.175 -2.345 0.999 -".into()));
}
