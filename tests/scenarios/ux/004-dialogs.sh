# The step dialogs as a user meets them. Look for: where focus starts; can
# a filter be done with the keyboard alone (type, Enter); how the filter bar
# reads; whether Data Type and Rename say what they will do.
start people.parquet
click 195 221
click 825 60
shot 1-filter-dialog
type Madrid
shot 2-value-typed
key Return
shot 3-filter-bar
click 260 221
click 825 60
shot 4-filter-again-on-age
key Escape
click 945 178
click 260 221
click 183 17
click 744 60
shot 5-data-type-dialog
key Escape
click 55 45
shot 6-rename-dialog
stop
