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
