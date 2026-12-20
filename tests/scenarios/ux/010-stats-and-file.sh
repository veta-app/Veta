# The details pane: Stats for a text, a date, a decimal with nulls and a
# timestamp column; the summary of all columns; the File tab. Look for: are
# the numbers readable and named plainly; what each type shows.
start sales.parquet
click 1078 152
click 256 178
shot 1-stats-text
click 155 178
shot 2-stats-date
click 600 178
shot 3-stats-decimal-nulls
click 870 178
shot 4-stats-timestamp
click 1085 184
wait_s 1
shot 5-summary
key Escape
click 1130 152
shot 6-file-tab
stop
