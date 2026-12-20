"""How the fixed test files in this folder were made (#291).

The files are kept as they are and never regenerated: scenarios check
exact values, and a newer library could write them differently. This
script is the record of what each holds. To add a file, add a function
here, run only it, and list the file in README.md.

Made with pyarrow 26.0.1, duckdb 2.0.1 and polars 2.2.0:
    python make.py people sales ...
"""

import datetime as dt
import sys
from decimal import Decimal

import pyarrow as pa
import pyarrow.parquet as pq


def people():
    """12 people, 3 row groups (5, 5, 2), snappy, file metadata."""
    d = dt.date
    table = pa.table(
        {
            "id": pa.array(range(1, 13), pa.int64()),
            "name": ["Ana", "Ben", "Carla", "Dan", "Eva", "Félix",
                     "Gina", "Hugo", "Inés", "Jon", "Karen", "Luis"],
            "city": ["Madrid", "Paris", "Madrid", None, "Lisbon", "Paris",
                     "Madrid", "Berlin", "Lisbon", None, "Berlin", "Madrid"],
            "age": pa.array([34, 28, 45, 19, 52, 38, 27, 61, 23, 30, 41, 36], pa.int32()),
            "score": [7.5, 6.0, 9.25, None, 8.0, 5.5, 7.0, 4.75, 9.5, 6.25, None, 8.5],
            "joined": [d(2021, 3, 14), d(2022, 7, 1), d(2020, 1, 31), d(2025, 11, 2),
                       d(2019, 5, 20), d(2023, 2, 28), d(2024, 2, 29), d(2018, 9, 9),
                       d(2025, 6, 15), d(2022, 12, 31), d(2021, 10, 5), d(2020, 4, 1)],
            "active": [True, False, True, True, False, True, None, True, False, True, True, False],
        }
    )
    table = table.replace_schema_metadata({"source": "veta test files", "team": "qa"})
    pq.write_table(table, "people.parquet", row_group_size=5, compression="snappy")


def sales():
    """40 orders written by DuckDB: decimal prices, a time zone, zstd."""
    import duckdb

    duckdb.sql(
        """
        COPY (
          SELECT
            1000 + i AS order_id,
            DATE '2026-01-01' + ((i * 7) % 90)::INTEGER AS day,
            ['North', 'South', 'East', 'West'][(i % 4) + 1] AS region,
            ['Pens', 'Paper', 'Ink', 'Stapler', 'Folder'][(i * 3 % 5) + 1] AS product,
            ((i * 13) % 9 + 1)::INTEGER AS qty,
            ([1.20, 4.99, 18.50, 7.25, 0.85][(i * 3 % 5) + 1])::DECIMAL(8, 2) AS unit_price,
            CASE WHEN i % 6 = 0 THEN NULL ELSE ((i * 5) % 4) * 0.05 END AS discount,
            ['Acme', 'Globex', 'Initech', 'Umbrella', 'Hooli', 'Stark'][(i * 5 % 6) + 1] AS customer,
            (TIMESTAMPTZ '2026-01-01 09:00:00+00' + to_minutes((i * 731) % 100000)) AS placed_at
          FROM range(1, 41) t(i)
          ORDER BY order_id
        ) TO 'sales.parquet' (FORMAT parquet, COMPRESSION zstd)
        """
    )


def nested():
    """6 rows of structs, lists, maps, a list of structs and a fixed-size list."""
    address = pa.struct([("street", pa.string()), ("city", pa.string()), ("zip", pa.int32())])
    order = pa.struct([("item", pa.string()), ("qty", pa.int32()), ("price", pa.float64())])
    table = pa.table(
        {
            "id": pa.array(range(1, 7), pa.int64()),
            "address": pa.array(
                [
                    {"street": "Calle Mayor 1", "city": "Madrid", "zip": 28013},
                    {"street": "Rue de Rivoli 5", "city": "Paris", "zip": 75001},
                    None,
                    {"street": None, "city": "Lisbon", "zip": 1100},
                    {"street": "Unter den Linden 7", "city": "Berlin", "zip": 10117},
                    {"street": "Gran Vía 30", "city": "Madrid", "zip": None},
                ],
                address,
            ),
            "tags": pa.array(
                [["new", "vip"], [], None, ["vip"], ["old", "new", "sale"], ["sale", None]],
                pa.list_(pa.string()),
            ),
            "counts": pa.array(
                [[("a", 1), ("b", 2)], [], None, [("a", 5)], [("c", 3), ("a", 0)], [("b", 7)]],
                pa.map_(pa.string(), pa.int64()),
            ),
            "orders": pa.array(
                [
                    [{"item": "Pens", "qty": 2, "price": 1.2}, {"item": "Ink", "qty": 1, "price": 18.5}],
                    [],
                    None,
                    [{"item": "Paper", "qty": 10, "price": 4.99}],
                    [{"item": "Folder", "qty": 3, "price": 0.85}, {"item": "Pens", "qty": None, "price": 1.2},
                     {"item": "Stapler", "qty": 1, "price": 7.25}],
                    [{"item": None, "qty": 1, "price": None}],
                ],
                pa.list_(order),
            ),
            "point": pa.array(
                [[40.4, -3.7], [48.9, 2.35], None, [38.7, -9.1], [52.5, 13.4], [40.4, -3.7]],
                pa.list_(pa.float64(), 2),
            ),
        }
    )
    pq.write_table(table, "nested.parquet", compression="snappy")


def messy():
    """Text as it comes from forms and spreadsheets: spaces, case, separators."""
    table = pa.table(
        {
            "raw_name": ["  ana garcía ", "BEN  SMITH", "Carla Ruiz", "", None,
                         "dan o'neil", " Eva  Lopez", "félix   martín", "GINA", "hugo b."],
            "amount_text": ["1,234.50", "12.5", "-7", "", None, "1.000.000,25", "3,5",
                            "abc", " 42 ", "0.001"],
            "date_text": ["03/01/2026", "31/12/2025", "29/02/2024", "29/02/2025", "",
                          None, "1/2/2026", "2026-01-15", "15.03.2026", "07/07/2007"],
            "code": ["A-001-ES", "B-002-FR", "C-003", "D-004-PT-X", None,
                     "", "E-005-DE", "F-006-ES", "G-7-IT", "H-008-ES"],
            "email": ["ana@example.com", "BEN@EXAMPLE.COM", "carla@example", None, "",
                      "dan@example.org", "eva@example.com ", "felix@example.es", "gina@", "hugo@example.com"],
        }
    )
    pq.write_table(table, "messy.parquet", compression="none")


def types():
    """4 rows, a column per less common type; row 3 is null everywhere."""
    tz = "Europe/Madrid"
    table = pa.table(
        {
            "i8": pa.array([-128, 0, None, 127], pa.int8()),
            "u16": pa.array([0, 1, None, 65535], pa.uint16()),
            "u64": pa.array([0, 1, None, 18446744073709551615], pa.uint64()),
            "f32": pa.array([1.5, -0.25, None, 3.4e38], pa.float32()),
            "dec": pa.array([Decimal("123.456"), Decimal("-0.001"), None, Decimal("999999999.999")],
                            pa.decimal128(12, 3)),
            "time": pa.array([dt.time(0, 0), dt.time(12, 30, 15, 500000), None, dt.time(23, 59, 59)],
                             pa.time64("us")),
            "dur": pa.array([0, 1500, None, 86400000], pa.duration("ms")),
            "ts_tz": pa.array([dt.datetime(2026, 3, 29, 0, 30, tzinfo=dt.timezone.utc),
                               dt.datetime(2026, 3, 29, 1, 30, tzinfo=dt.timezone.utc),
                               None,
                               dt.datetime(2026, 10, 25, 1, 30, tzinfo=dt.timezone.utc)],
                              pa.timestamp("us", tz)),
            "ts_ms": pa.array([dt.datetime(1970, 1, 1), dt.datetime(2000, 2, 29, 23, 59, 59),
                               None, dt.datetime(2038, 1, 19, 3, 14, 8)], pa.timestamp("ms")),
            "bin": pa.array([b"", b"\x00\x01", None, b"veta"], pa.binary()),
            "big_text": pa.array(["", "ñandú", None, "a" * 40], pa.large_string()),
            "dict": pa.array(["red", "green", None, "red"]).dictionary_encode(),
        }
    )
    pq.write_table(table, "types.parquet", compression="gzip")


def empty():
    """No rows, three columns."""
    table = pa.table({"id": pa.array([], pa.int64()), "name": pa.array([], pa.string()),
                      "when": pa.array([], pa.date32())})
    pq.write_table(table, "empty.parquet")


def from_polars():
    """Written by Polars: its defaults (zstd, string views or large types),
    a categorical, a list, a struct, a time zone and a duration."""
    import polars as pl

    df = pl.DataFrame(
        {
            "id": [1, 2, 3, 4, 5, 6],
            "city": pl.Series(["Madrid", "Paris", "Madrid", None, "Lisbon", "Paris"],
                              dtype=pl.Categorical),
            "tags": [["a", "b"], [], None, ["c"], ["a"], ["b", "c", "d"]],
            "point": [{"x": 1.0, "y": 2.0}, {"x": 0.5, "y": None}, None,
                      {"x": -1.0, "y": 3.5}, {"x": 2.0, "y": 0.0}, {"x": 9.0, "y": 9.0}],
            "at": pl.Series([dt.datetime(2026, 1, d, 9, 30) for d in range(1, 7)])
                    .dt.replace_time_zone("Europe/Madrid"),
            "took": pl.Series([dt.timedelta(minutes=m) for m in (5, 90, 0, 61, 1440, 2)]),
            "price": pl.Series(["10.50", "3.99", "0.01", "100.00", None, "7.25"])
                       .str.to_decimal(scale=2),
        }
    )
    df.write_parquet("from-polars.parquet", row_group_size=4)


def from_duckdb():
    """Written by DuckDB: its decimal, UUID, enum, map, list, time zone and
    hugeint types, in row groups of 3."""
    import duckdb

    duckdb.sql("""
        CREATE TYPE mood AS ENUM ('sad', 'ok', 'happy');
        COPY (
          SELECT * FROM (VALUES
            (1, 12.345::DECIMAL(18,3), 'f47ac10b-58cc-4372-a567-0e02b2c3d479'::UUID,
             'ok'::mood, MAP {'a': 1, 'b': 2}, [1, 2, 3],
             TIMESTAMPTZ '2026-03-01 10:00:00+00', 170141183460469231731687303715884105727::HUGEINT),
            (2, -0.5::DECIMAL(18,3), '00000000-0000-0000-0000-000000000000'::UUID,
             'happy'::mood, MAP {'c': 3}, [], TIMESTAMPTZ '2026-03-02 23:59:59+00', 0::HUGEINT),
            (3, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
            (4, 1000000.001::DECIMAL(18,3), 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::UUID,
             'sad'::mood, MAP {}, [4], TIMESTAMPTZ '2000-01-01 00:00:00+00', -1::HUGEINT)
          ) t(id, amount, uid, mood, counts, nums, seen, big)
        ) TO 'from-duckdb.parquet' (FORMAT parquet, ROW_GROUP_SIZE 3);
    """)


def legacy():
    """The layout of older writers such as Spark and Hive: INT96 timestamps,
    lists in the old two-level form, format 1.0, no statistics."""
    table = pa.table(
        {
            "id": pa.array([1, 2, 3], pa.int32()),
            "name": ["x", "y", None],
            "seen": pa.array([dt.datetime(2026, 5, 1, 12, 0), None,
                              dt.datetime(1999, 12, 31, 23, 59, 59)], pa.timestamp("ns")),
            "scores": pa.array([[1, 2], None, []], pa.list_(pa.int64())),
        }
    )
    pq.write_table(table, "legacy.parquet", version="1.0", use_deprecated_int96_timestamps=True,
                   use_compliant_nested_type=False, write_statistics=False, compression="snappy")


for name in sys.argv[1:] or ["people", "sales", "nested", "messy", "types", "empty",
                             "from_polars", "from_duckdb", "legacy"]:
    globals()[name]()
