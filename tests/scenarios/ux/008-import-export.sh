# The Import dialog with the mouse, the step with the types it gave, then
# Export. Look for: can a column's type be changed from the preview; are the
# choices named plainly; does the step say each column's type, and Source
# show the file's text; what the Export dialog asks before the file dialog.
start products.csv
shot 1-import-dialog
click 330 252
shot 2-type-list-open
click 330 252
click 990 698
shot 3-imported
click 1038 187
shot 4-source
click 1235 223
wait_s 1
shot 5-types-dialog
key Escape
click 435 67
wait_s 1
shot 6-export-dialog
stop
