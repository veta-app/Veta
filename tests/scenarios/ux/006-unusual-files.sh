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
