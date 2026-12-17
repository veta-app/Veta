# Nested data, the right-click menu and the other ribbon tabs. Look for: how
# structs, lists and maps read in cells; whether expand/collapse is
# discoverable; what the right-click menu offers; whether the Columns and
# Nested tabs say what is possible for the selected column; the File tab.
start nested.parquet
shot 1-nested-open
click 1130 152
shot 2-file-tab
click 264 17
shot 3-nested-ribbon
click 160 221
shot 4-struct-cell-selected
right 160 247
shot 5-right-click-menu
key Escape
click 183 17
shot 6-columns-ribbon
stop
