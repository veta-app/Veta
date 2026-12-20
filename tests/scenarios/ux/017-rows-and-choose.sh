# The Rows dialog (insert, keep, remove: count and place) and the list for
# picking columns to keep or remove (as GUI scenario 019). Look for: does
# the dialog say which rows it will touch; how a bad count is shown; how
# the column list starts.
start people.parquet
click 150 273
click 107 17
click 292 60
shot 1-insert-rows
key ctrl+a
type 0
wait_s 1
shot 2-bad-count
key Escape
click 196 60
shot 3-remove-rows
key Escape
click 182 17
click 280 60
shot 4-remove-columns
click 462 215
shot 5-select-all
click 805 619
wait_s 1
shot 6-after-ok
stop
