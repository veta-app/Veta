# The Steps pane on a chain of steps: a formula column, a filter on it,
# then removing the formula step under the filter. Look for: how a
# broken step shows; what the pane offers. The dialog's OK stays where it
# is while typing; under the filter the step's buttons are greyed out, and
# say why; a true/false column's value is picked. (#351, #340)
start sales.parquet
right 390 185
click 496 352
wait_s 1
shot 0-empty-formula
type '[qty] >= 5'
click 518 206
key ctrl+a
type big
shot 1-preview
click 741 605
wait_s 2
right 470 185
shot 2-new-column-menu
click 529 577
wait_s 1
shot 3-filter-dialog
click 955 499
wait_s 2
shot 4-filtered
click 1259 223
wait_s 2
shot 5-remove-while-filtered
click 1232 151
click 946 178
wait_s 1
click 1259 223
wait_s 2
shot 6-formula-step-removed
stop
