# A step broken by removing the one before it (as GUI scenario 013): rename
# qty, add a formula using the new name, delete the rename. Look for: the
# question before deleting it (#326), how the broken step is shown, whether
# the message says how to fix it, what can still be done.
start sales.parquet
click 400 178
click 182 17
click 64 44
key ctrl+a
type "units"
key Return
click 517 65
type "[units] * 2"
double 518 206
type "double"
key Return
shot 1-two-steps
click 1259 223
shot 2-asks-first
click 802 454
shot 2-rename-deleted
click 600 400
shot 3-click-table
double 600 300
shot 4-try-edit
stop
