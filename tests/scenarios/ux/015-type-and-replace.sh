# Data Type on text dates and amounts, and Replace Values (as GUI scenario
# 012). Look for: does the preview show what fails before OK; is the date
# format explained; what Replace offers for case and whole cells.
start messy.parquet
click 330 178
click 182 17
click 743 65
shot 1-type-dialog
click 710 310
shot 2-type-list
click 576 507
shot 3-dates
click 710 343
type '%d/%m/%Y'
wait_s 1
shot 4-date-format
click 855 538
shot 5-after-ok
click 90 178
click 847 44
shot 6-replace-dialog
type '  '
click 655 403
type ' '
shot 7-replace-filled
click 835 482
shot 8-after-replace
stop
