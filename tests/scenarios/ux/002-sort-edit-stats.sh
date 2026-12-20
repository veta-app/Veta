# Sort, edit and look at stats with the mouse only. Look for: what Load
# Recipe does with no file open; whether a sort shows on the column and in
# Steps; how an edit looks while typing and after Enter; whether Stats for a
# column is easy to read.
start
click 532 45
shot 1-load-recipe-no-file
key Escape
stop
start people.parquet
click 252 185
shot 2-age-column-selected
click 1050 91
shot 3-sorted-descending
double 270 247
type 99
shot 4-editing
key Return
shot 5-after-enter
click 1078 152
shot 6-stats-tab
key ctrl+z
click 1020 152
shot 7-undone-steps
stop
