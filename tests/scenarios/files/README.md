# Fixed test files

Small files the scenarios start from. They are kept as they are, never
regenerated: scenarios check exact values. `make.py` records how the
Parquet files were made (pyarrow 26.0.1, DuckDB 2.0.1, Polars 2.2.0).

| File | Made by | Holds |
|---|---|---|
| `people.parquet` | pyarrow | 12 people: id, name (accents), city (2 nulls), age (int32), score (2 nulls), joined (date, a 29 February), active (bool, 1 null); 3 row groups (5, 5, 2), snappy, file metadata `source`, `team` |
| `sales.parquet` | DuckDB | 40 orders: order_id, day, region, product, qty, unit_price (decimal(8,2)), discount (decimal, 6 nulls), customer, placed_at (timestamp, UTC); zstd |
| `nested.parquet` | pyarrow | 6 rows: address (struct), tags (list of text, empty and null lists), counts (map text → int64), orders (list of structs), point (fixed-size list of 2); one row null in every nested column |
| `messy.parquet` | pyarrow | 10 rows of text as typed in forms: names with spaces and mixed case, amounts with `,` and `.`, dates in several formats, codes with `-`, emails; empty strings and nulls; uncompressed |
| `types.parquet` | pyarrow | 4 rows of less common types: int8, uint16, uint64, float32, decimal128(12,3), time, duration, timestamp in Europe/Madrid, timestamp (ms), binary, large text, dictionary; row 3 null everywhere; gzip |
| `empty.parquet` | pyarrow | no rows; id, name, when |
| `products.csv` | by hand | 5 products, comma-separated, a quoted value with a comma, empty cells |
| `ventas_es.csv` | by hand | Spanish style: `;` separator, decimal comma, dd/mm/yyyy dates, an empty and a bad number |
| `product-types.json` | by hand | the types of `products.csv`'s columns, for `convert-file --types` |
| `ventas-types.json` | by hand | the types of `ventas_es.csv`'s columns with how each is written, and an error column |
| `people-types.json` | by hand | a recipe that gives the columns of `people.parquet`, written as CSV with a decimal comma, their types back |
| `events.ndjson` | by hand | 4 JSON lines with a nested user object, a list, a null and a key appearing late |
| `signups.ndjson` | by hand | 4 JSON lines with dates as text: ISO dates, times with offsets, dd/mm/yyyy, and one inside an object |
| `top-sales.json` | by hand | a recipe for `sales.parquet`: filter, formula column, sort, keep columns |
| `broken-recipe.json` | by hand | a recipe that names columns `sales.parquet` doesn't have |
| `clean-messy.json` | by hand | a recipe for `messy.parquet`: trim, title case, replace, lower case, casts with formats, split, rename, fill nulls, drop nulls, sort |
| `stale-column-recipe.json` | by hand | a formula naming a column an earlier step renamed |
| `typo-recipe.json` | by hand | a step whose `columns` is text instead of a list |
| `last-order.json` | by hand | a recipe for `sales.parquet`: a filter with AND/OR/NOT, a two-key sort, unique, shift, an inserted column, a set cell, keep and reorder columns, reverse |
| `excel-names-recipe.json` | by hand | a filter using a spreadsheet function name (`ISNULL`) |
| `order-lines.json` | by hand | a recipe for `nested.parquet`: unnest a struct, explode a list of structs, unnest it, filter, a formula on the new columns, implode back per id and city |
| `nested-fields.json` | by hand | a recipe for `nested.parquet`: add and remove struct fields (in a struct and inside a list), explode a list of text, drop columns |
| `report-columns.json` | by hand | a recipe for `sales.parquet`: a two-key sort, then formulas with dates (`start_of`, `format`, `weekday`, `+ days`), rounding, a running total, `ifs`, text (`concat_with`, `upper`, `left`, `pad_start`, `cast`), keep columns |
| `people-rows.json` | by hand | a recipe for `people.parquet`: reverse, drop and keep rows by position, insert rows, merge and combine columns, move a column, shift all columns, fill nulls up |
| `from-polars.parquet` | Polars | 6 rows with Polars' defaults (zstd): a categorical, a list, a struct, a time zone, a duration, a decimal; row groups of 4 |
| `from-duckdb.parquet` | DuckDB | 4 rows of DuckDB types: decimal, UUID, enum, map, list, timestamp with time zone, hugeint; one row null everywhere; row groups of 3 |
| `legacy.parquet` | pyarrow | 3 rows laid out as Spark and Hive write: INT96 timestamps, two-level lists, format 1.0, no statistics |
| `app-sales-recipe.json` | the app (gui scenario 026) | a recipe for `sales.parquet` saved from the app, applied with veta-cli in cli scenario 031 |
| `big-east.json` | by hand | a recipe for the large-file scenarios' sales file: filter on region and amount, a rounded formula, a sort |
| `big-biggest-first.json` | by hand | a recipe for the same file: sort every row by amount, then id |
