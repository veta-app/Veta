# Two files in tabs, the Rows tab and the column header's right-click menu.
# Look for: can you tell the tabs apart and which has changes; what the Rows
# tab offers; what the header menu holds. The tabs come in either order
# (#329), so the edit lands in whichever file is first.
start people.parquet sales.parquet
shot 1-two-tabs
click 107 17
shot 2-rows-tab
right 140 178
shot 3-header-menu
key Escape
click 60 760
shot 4-first-tab
click 30 52
shot 5-filter-from-rows-tab
key Escape
right 20 300
shot 6-row-menu
key Escape
double 260 247
key ctrl+a
type "29"
key Return
shot 7-edited
click 200 760
shot 8-changed-tab-in-background
click 130 760
shot 9-close-unsaved
stop
