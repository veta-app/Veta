//! A convert step too large to keep in memory: every value is still checked,
//! and the columns are converted again as they are read. In a file of its
//! own, as the memory budget is the whole process's.

#![allow(clippy::unwrap_used)] // Tests.

use std::sync::Arc;

use veta_core::arrow::array::{ArrayRef, RecordBatch, StringArray};
use veta_core::arrow::datatypes::{DataType, Field, Schema};
use veta_core::display::format_batch;
use veta_core::transforms::cast::{Cast, CastOptions, OnError};
use veta_core::{DataFrame, memory};

const ROWS: usize = 100_000;

/// `n`, a number (but for `odd`, a row's), and a long `label`.
fn text(odd: Option<usize>) -> DataFrame {
    let schema = Arc::new(Schema::new(vec![
        Field::new("n", DataType::Utf8, true),
        Field::new("label", DataType::Utf8, true),
    ]));
    let label = "x".repeat(1000);
    let numbers = (0..ROWS).map(|i| match odd == Some(i) {
        true => "odd".to_owned(),
        false => i.to_string(),
    });
    let columns: Vec<ArrayRef> = vec![
        Arc::new(StringArray::from_iter_values(numbers)),
        Arc::new(StringArray::from_iter_values(std::iter::repeat_n(
            &label, ROWS,
        ))),
    ];
    let batch = RecordBatch::try_new(schema.clone(), columns).unwrap();
    DataFrame::from_batches(schema, vec![batch]).unwrap()
}

#[test]
fn a_cast_over_the_memory_budget_checks_every_value() {
    memory::set_budget(Some(memory::MIN_BUDGET));
    let options = CastOptions {
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    let casts = vec![
        Cast::new("n", DataType::Int64, &options),
        Cast::new("label", DataType::LargeUtf8, &options),
    ];
    let typed = text(None).cast_columns(casts.clone()).unwrap();
    let last = format_batch(&typed.rows(ROWS - 1..ROWS).unwrap()).unwrap();
    assert_eq!(last[0][0].as_deref(), Some("99999"));
    assert_eq!(last[0][1].as_ref().map(String::len), Some(1000));
    assert_eq!(typed.column("n").unwrap().count_values().unwrap(), 100_000);

    let error = text(Some(ROWS - 1)).cast_columns(casts).unwrap_err();
    assert!(error.to_string().contains("\"odd\" in column n"), "{error}");
}
