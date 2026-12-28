# Ribbon commands without the mouse (#308). Look for: does Ctrl+Shift+L open
# the filter dialog ready to type; does Shift+F10 open the menu under the
# cell, header or row selected, with an entry clearly highlighted; do the
# arrows and Enter work it while the table under it stays still; does the
# keyboard return to the table after Escape.
start people.parquet
key Down Right Right
key ctrl+shift+l
shot 1-filter
key Escape
key shift+F10
shot 2-cell-menu
key Down Down
shot 3-two-down
key x
key Escape Down
shot 4-closed-and-moved
key ctrl+space
key shift+F10
shot 5-column-menu
key Down Down Down Down Down Down Down
shot 6-rename
key Return
type town
key Return
shot 7-renamed
key shift+space Menu End
shot 8-row-menu
key Return
shot 9-row-deleted
key F1
shot 10-shortcuts
stop
