# Data Type on text dates and amounts, and Replace Values (as GUI scenario
# 012). Look for: does the dialog open on dates with their format (#338);
# does the preview show what fails before OK; is the date format explained;
# what Replace offers for case and whole cells, and what it shows of spaces.
start messy.parquet
click 330 178
click 182 17
click 743 65
shot 1-type-dialog
click 855 538
wait_s 1
shot 2-after-ok
click 1238 151
click 90 178
click 847 44
shot 3-replace-dialog
type '  '
click 655 363
type ' '
shot 4-replace-filled
click 840 523
shot 5-after-replace
stop
