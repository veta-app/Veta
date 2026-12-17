# The Formula dialog and the Steps pane with the mouse. Look for: is there
# help on the formula syntax and column names; how errors show; what a step
# offers when clicked or right-clicked.
start sales.parquet
click 400 178
click 182 17
click 517 65
shot 1-formula-dialog
type "[qty] * [unit"
shot 2-typing-formula
key ctrl+a
type "[qty] * [unit_price]"
double 518 206
type "total"
click 945 202
type "round"
shot 3-function-search
click 860 268
shot 4-function-inserted
click 741 605
shot 5-ok-with-error
click 518 250
key ctrl+a
type "round([qty] * [unit_price], 2)"
shot 6-fixed
key Return
shot 7-added
click 1040 186
shot 8-source-step
right 1040 214
shot 9-step-menu
key Escape
click 1040 214
shot 10-step-selected
stop
