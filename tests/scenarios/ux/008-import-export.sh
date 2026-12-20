# The Import dialog with the mouse, then Export. Look for: can a column's
# type be changed from the preview; are the choices named plainly; what the
# Export dialog asks before the file dialog.
start products.csv
shot 1-import-dialog
click 330 252
shot 2-type-list-open
click 330 252
click 990 698
shot 3-imported
click 435 67
shot 4-export-dialog
stop
