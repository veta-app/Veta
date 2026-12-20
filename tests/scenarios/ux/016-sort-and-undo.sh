# Sort dialog with two keys, then undo and redo from the ribbon. Look for:
# how keys are added and ordered; where nulls go; what undo shows. Ctrl+Z
# used to show stale numbers under the software renderer (#340, worked around).
start sales.parquet
click 107 17
shot 1-rows-tab
click 255 221
click 411 90
shot 2-sort-dialog
click 413 382
shot 3-two-keys
click 584 358
shot 4-column-list
click 443 499
click 820 358
shot 5-direction-list
click 806 414
click 905 517
shot 6-sorted
click 40 17
shot 7-home-tab
key ctrl+z
wait_s 3
shot 8-undone
key ctrl+y
shot 9-redone
stop
