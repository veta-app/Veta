//! Recipes: every step listed, written and read back, and applied to
//! another frame with the same result.

use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, ListArray, StringArray, StructArray};
use arrow::datatypes::{DataType, Field, Fields, Int64Type, Schema};
use arrow::record_batch::RecordBatch;

use super::*;
use crate::display::type_name;
use crate::display::{PathPart, format_batch};
use crate::error::ErrorCode;
use crate::expr::{Invalid, col, parse};
use crate::frame::{Fill, Order, ReplaceOptions};
use crate::ops::{Columns, Keep};
use crate::transforms::cast::{Cast, CastOptions, OnError};
use crate::transforms::split::SplitBy;
use crate::transforms::text::TextOp;

/// id 0..n, name "Name i" (null every 4th), amount i/2 as text (null every
/// 5th), point {x: i}, tags [i, i+1] (empty every 3rd).
fn frame(n: i64) -> DataFrame {
    let point = Fields::from(vec![Field::new("x", DataType::Int64, true)]);
    let item = Arc::new(Field::new("item", DataType::Int64, true));
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("name", DataType::Utf8, true),
        Field::new("amount", DataType::Utf8, true),
        Field::new("point", DataType::Struct(point.clone()), true),
        Field::new("tags", DataType::List(item), true),
    ]));
    let names: StringArray = (0..n)
        .map(|i| (i % 4 != 0).then(|| format!("Name {i}")))
        .collect();
    let amounts: StringArray = (0..n)
        .map(|i| (i % 5 != 0).then(|| format!("{}", i as f64 / 2.0)))
        .collect();
    let xs: ArrayRef = Arc::new(Int64Array::from_iter_values(0..n));
    let tags = ListArray::from_iter_primitive::<Int64Type, _, _>((0..n).map(|i| {
        Some(match i % 3 {
            0 => vec![],
            _ => vec![Some(i), Some(i + 1)],
        })
    }));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from_iter_values(0..n)),
            Arc::new(names),
            Arc::new(amounts),
            Arc::new(StructArray::new(point, vec![xs], None)),
            Arc::new(tags),
        ],
    )
    .unwrap();
    DataFrame::from_batches(schema, vec![batch]).unwrap()
}

fn all(df: &DataFrame) -> Vec<Vec<Option<String>>> {
    format_batch(&df.rows(0..df.num_rows().unwrap()).unwrap()).unwrap()
}

/// `made` (steps added to `frame(20)`) as a recipe, written, read and
/// applied to a new `frame(20)`: the same steps and the same data.
fn round_trip(made: DataFrame) -> Recipe {
    let recipe = Recipe::of(&made, "test").unwrap();
    let read = Recipe::from_json(&recipe.to_json().unwrap()).unwrap();
    assert_eq!(read, recipe);
    let applied = read.apply(&frame(20)).unwrap();
    assert_eq!(applied.ops().unwrap(), made.ops().unwrap());
    assert_eq!(applied.column_types(), made.column_types());
    assert_eq!(all(&applied), all(&made));
    read
}

#[test]
fn column_steps_round_trip() {
    let df = frame(20)
        .rename([("name", "label")])
        .unwrap()
        .insert_column("note", DataType::Utf8, 1)
        .unwrap()
        .move_columns(["amount"], 0)
        .unwrap()
        .cast(
            "amount",
            DataType::Float64,
            CastOptions {
                on_error: OnError::Fail,
                ..Default::default()
            },
        )
        .unwrap()
        .cast_columns(vec![
            Cast::new("id", DataType::Int32, &CastOptions::default()),
            Cast::new("amount", DataType::Float32, &CastOptions::default()),
        ])
        .unwrap()
        .fill_null("amount", Fill::value(-1.5))
        .unwrap()
        .fill_null("label", Fill::Down)
        .unwrap()
        .replace("label", "Name", "N", ReplaceOptions::default())
        .unwrap()
        .replace("note", None::<&str>, "x\"y", ReplaceOptions::default())
        .unwrap()
        .format_text(["label"], TextOp::Upper)
        .unwrap()
        .apply_formula(
            "net",
            parse("[amount] * 2 + id", &frame(1).schema()).unwrap(),
            Invalid::Fail,
        )
        .unwrap()
        .shift("net", 2)
        .unwrap()
        .add_field("point", &[], "y", DataType::Int32)
        .unwrap()
        .remove_field("point", &[], "x")
        .unwrap()
        .split(
            "label",
            SplitBy::Delimiter {
                delimiter: " ".into(),
                parts: 2,
            },
        )
        .unwrap()
        .merge_columns(["label.0", "label.1"], "-", "joined")
        .unwrap()
        .combine_columns(["joined", "net"], "pair")
        .unwrap()
        .unnest("point")
        .unwrap()
        .split_part("amount", SplitBy::Positions(vec![1]), 1)
        .unwrap()
        .drop_columns(["note"])
        .unwrap();
    let mut mask = vec![true; df.num_columns()];
    mask[0] = false;
    let df = df.keep_columns(Columns::Mask(mask)).unwrap();
    let recipe = round_trip(df);
    assert_eq!(recipe.steps.len(), 21);
}

#[test]
fn row_steps_round_trip() {
    let schema = frame(1).schema();
    let df = frame(20)
        .filter(parse("id >= 2 AND NOT is_null(name)", &schema).unwrap())
        .unwrap()
        .sort([("amount", Order::Desc), ("id", Order::Asc)], true)
        .unwrap()
        .reverse()
        .unwrap()
        .insert_rows(1, 2)
        .unwrap()
        .drop_rows(vec![0, 3])
        .unwrap()
        .keep_rows(0..10)
        .unwrap()
        .set(0, "name", "edited")
        .unwrap()
        .set(1, "id", 99)
        .unwrap()
        .set(2, "amount", crate::frame::Null)
        .unwrap()
        .drop_nulls(["id"])
        .unwrap()
        .unique(["amount"], Keep::Last)
        .unwrap()
        .sample(0.9, 7)
        .unwrap()
        .shift_all(-1)
        .unwrap()
        .buffer()
        .unwrap();
    let recipe = round_trip(df);
    // The cell edits in a row are one step.
    assert!(recipe.steps.contains(&Op::Set {
        cells: vec![
            Cell {
                row: 0,
                column: "name".into(),
                value: Some("edited".into())
            },
            Cell {
                row: 1,
                column: "id".into(),
                value: Some("99".into())
            },
            Cell {
                row: 2,
                column: "amount".into(),
                value: None
            },
        ]
    }));
    round_trip(
        frame(20)
            .keep_rows((0..20).map(|i| i % 3 != 1).collect::<Vec<bool>>())
            .unwrap(),
    );
    round_trip(
        frame(20)
            .explode("tags")
            .unwrap()
            .implode(["id"], ["tags"])
            .unwrap(),
    );
    round_trip(
        frame(20)
            .unnest_all("point")
            .unwrap()
            .reorder_columns(vec![4, 0, 1, 2, 3])
            .unwrap(),
    );
}

#[test]
fn written_as_methods() {
    let json = |op: &Op| serde_json::to_string(op).unwrap();
    assert_eq!(json(&Op::Reverse), r#""reverse""#);
    assert_eq!(
        json(&Op::Filter {
            condition: "[a] > 1".into()
        }),
        r#"{"filter":{"condition":"[a] > 1"}}"#
    );
    assert_eq!(
        json(&Op::Sort {
            keys: vec![("a".into(), Order::Desc)],
            nulls_first: false
        }),
        r#"{"sort":{"keys":[["a","desc"]],"nulls_first":false}}"#
    );
    assert_eq!(
        json(&Op::FillNull {
            column: "a".into(),
            with: FillWith::Value(Some("0".into()))
        }),
        r#"{"fill_null":{"column":"a","with":{"value":"0"}}}"#
    );
    assert_eq!(
        json(&Op::KeepRows {
            rows: (0..10).into()
        }),
        r#"{"keep_rows":{"rows":{"from":0,"to":10}}}"#
    );
    assert_eq!(
        json(&Op::DropColumns {
            columns: Columns::All
        }),
        r#"{"drop_columns":{"columns":"all"}}"#
    );
    assert_eq!(
        json(&Op::AddField {
            column: "c".into(),
            path: vec![PathPart::Index(0), PathPart::Field("f".into())],
            name: "g".into(),
            data_type: DataType::Utf8
        }),
        r#"{"add_field":{"column":"c","path":["[]","f"],"name":"g","type":"string"}}"#
    );
    // Settings left out take their defaults.
    let text = r#"{"format": "veta-recipe", "version": 2, "steps": [
        {"apply_formula": {"name": "n", "formula": "id * 2"}},
        {"cast": {"column": "amount", "type": "float64"}},
        {"replace": {"column": "name", "find": "Name"}}
    ]}"#;
    let recipe = Recipe::from_json(text).unwrap();
    assert_eq!(
        recipe.steps[0],
        Op::ApplyFormula {
            name: "n".into(),
            formula: "id * 2".into(),
            invalid: Invalid::Nan,
            at: None,
        }
    );
    assert_eq!(
        recipe.steps[2],
        Op::Replace {
            column: "name".into(),
            find: Some("Name".into()),
            with: None,
            whole_cell: false,
            case_sensitive: true
        }
    );
    assert_eq!(recipe.apply(&frame(5)).unwrap().num_columns(), 6);
}

#[test]
fn source_is_left_out() {
    let dir = veta_testkit::TempDir::new();
    let path = dir.path().join("sales.parquet");
    let df = frame(10);
    df.write_parquet(&path, &df.writer_settings()).unwrap();
    let read = crate::read_parquet(&path, false)
        .unwrap()
        .reverse()
        .unwrap();
    assert!(matches!(read.ops().unwrap()[0], Op::ReadParquet { .. }));
    let recipe = Recipe::of(&read, "r").unwrap();
    assert_eq!(recipe.source_file.as_deref(), Some("sales.parquet"));
    assert_eq!(recipe.steps, [Op::Reverse]);
    let file = dir.path().join("r.json");
    recipe.save(&file).unwrap();
    assert_eq!(Recipe::load(&file).unwrap(), recipe);
    assert_eq!(frame(3).ops().unwrap(), [Op::Data]);
}

#[test]
fn errors() {
    let code = |r: Result<Recipe>| r.unwrap_err().code().unwrap();
    assert_eq!(
        code(Recipe::from_json(r#"{"steps": []}"#)),
        ErrorCode::NotARecipe
    );
    assert_eq!(
        code(Recipe::from_json(
            r#"{"format": "veta-recipe", "version": 1}"#
        )),
        ErrorCode::RecipeVersion
    );
    assert_eq!(
        code(Recipe::from_json(
            r#"{"format": "veta-recipe", "version": 2, "steps": [{"frobnicate": {}}]}"#
        )),
        ErrorCode::RecipeStepText
    );
    // The step that fails is named, with why.
    let recipe = Recipe::new(
        "r",
        vec![
            Op::Reverse,
            Op::Filter {
                condition: "nope > 1".into(),
            },
        ],
    );
    let error = recipe.apply(&frame(3)).unwrap_err();
    let crate::Error::Invalid(e) = &error else {
        panic!("{error:?}")
    };
    assert_eq!((e.code, e.arg("step")), (ErrorCode::RecipeStep, Some("1")));
    assert_eq!(
        Op::Data.apply(&frame(1)).unwrap_err().code(),
        Some(ErrorCode::DataNotSaved)
    );
    // An expression with no formula text can't be saved.
    let ranked = frame(3)
        .apply_formula("r", crate::expr::norm::rank_normal(col("id")), Invalid::Nan)
        .unwrap();
    assert_eq!(code(Recipe::of(&ranked, "r")), ErrorCode::NoFormulaText);
}

#[test]
fn mistakes_name_their_step() {
    let recipe = |steps: &str| {
        let text = format!(r#"{{"format": "veta-recipe", "version": 2, "steps": [{steps}]}}"#);
        Recipe::from_json(&text).unwrap_err().to_string()
    };
    assert_eq!(
        recipe(r#""reverse", {"drop_nulls": {"columns": "raw_name"}}"#),
        "Recipe step 1 (drop_nulls): columns must be \"all\" or a list of column names, \
         e.g. [\"name\"]"
    );
    assert!(
        recipe(r#"{"rename": {"columns": ["a"]}}"#)
            .starts_with("Recipe step 0 (rename): unknown field `columns`")
    );
    assert!(recipe("[1]").starts_with("Recipe step 0 must be an object with one key"));
}

#[test]
fn types_say_how_their_columns_are_written() {
    let read = CastOptions {
        decimal: ',',
        format: Some("%d/%m/%Y".into()),
        on_error: OnError::Fail,
        ..CastOptions::default()
    };
    let casts = types_from_json(
        r#"{"day": "date", "price": "float64",
            "total": {"type": "decimal(10, 2)", "decimal": ".", "thousands": ","},
            "seen": {"type": "timestamp[ms]", "format": "%Y-%m-%d", "on_error": "error_column"}}"#,
        &read,
    )
    .unwrap();
    let said: Vec<_> = casts
        .iter()
        .map(|c| {
            let o = &c.options;
            let format = o.format.as_deref();
            (
                c.column.as_str(),
                type_name(&c.to),
                o.decimal,
                o.thousands,
                format,
                o.on_error,
            )
        })
        .collect();
    let day = Some("%d/%m/%Y");
    assert_eq!(
        said,
        [
            ("day", "date".into(), ',', None, day, OnError::Fail),
            ("price", "float64".into(), ',', None, None, OnError::Fail),
            (
                "total",
                "decimal(10, 2)".into(),
                '.',
                Some(','),
                None,
                OnError::Fail
            ),
            (
                "seen",
                "timestamp[ms]".into(),
                ',',
                None,
                Some("%Y-%m-%d"),
                OnError::ErrorColumn
            ),
        ]
    );
}

#[test]
fn mistakes_in_types_are_named() {
    let error = |text: &str| {
        types_from_json(text, &CastOptions::default())
            .unwrap_err()
            .to_string()
    };
    let shape = "This is not a list of types";
    assert!(error("id,price").starts_with(shape));
    assert!(error("[\"id\"]").starts_with(shape));
    assert!(error(r#"{"id": 64}"#).starts_with(shape));
    let recipe = Recipe::new("r", vec![Op::Reverse]).to_json().unwrap();
    assert!(error(&recipe).starts_with(shape));
    assert!(error(r#"{"id": "#).starts_with("Types: EOF"));
    assert_eq!(
        error(r#"{"id": "colour"}"#),
        "Type of id: unknown type \"colour\""
    );
    assert!(
        error(r#"{"id": {"type": "int64", "sep": "."}}"#)
            .starts_with("Type of id: unknown field `sep`")
    );
}
