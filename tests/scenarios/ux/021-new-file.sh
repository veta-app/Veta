# A file from scratch: New, add a column from the right-click menu, add
# rows, type values. Look for: what the empty table says; how rows come to
# exist; what typing does. (#350)
start
click 35 60
wait_s 1
right 400 400
click 480 467
wait_s 1
type name
key Return
wait_s 1
shot 1-one-column
key ctrl+plus
wait_s 1
shot 2-ctrl-plus-no-rows
right 400 400
click 463 439
wait_s 1
type Ana
wait_s 1
shot 3-typed-after-menu
click 60 221
key ctrl+plus
wait_s 1
shot 4-ctrl-plus-after-click
type Ana
key Return
wait_s 1
shot 5-typed
type Bo
key Tab
wait_s 1
shot 6-tab-at-last-column
right 400 400
click 480 467
wait_s 1
type age
click 680 403
wait_s 1
shot 7-type-list
click 590 149
click 832 482
wait_s 1
click 130 221
type abc
key Return
wait_s 1
shot 8-text-in-number
click 130 221
type 34
key Return
wait_s 1
shot 9-number
stop
