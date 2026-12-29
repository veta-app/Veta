# Files that aren't the easy case. Look for: how less common types read
# (times, durations, binary, time zones); what an empty file shows; messy
# text; what opening a CSV directly does; how a broken file is reported.
start types.parquet
shot 1-types
stop
start empty.parquet
shot 2-empty
stop
start messy.parquet
shot 3-messy
stop
start products.csv
shot 4-csv-opened
stop
echo "not parquet" > bad.parquet
start bad.parquet
shot 5-broken-file
stop
# A UUID column: shown and typed with its dashes, and kept as a value.
start from-duckdb.parquet
shot 6-uuid
key Right Right
type "11111111-2222-3333-4444-555555555555"
key Return
shot 7-uuid-typed
key Up F2
shot 8-uuid-editing
key Escape
stop
