# Zoomed in (as for a user who needs larger text): do the ribbon, the
# table, the dialogs and the panes still fit a 1280×800 screen? (Ctrl++ is
# Insert Rows, as in spreadsheets; zoom is on the View tab and Ctrl+0.)
# Findings: #345.
start sales.parquet
click 332 17
click 410 44
click 410 44
click 410 44
click 410 44
wait_s 1
shot 1-zoomed
click 502 60
click 780 551
click 780 551
click 780 551
click 780 551
click 780 551
click 780 551
shot 2-font-size
click 848 694
wait_s 1
shot 3-large-ui
click 229 21
shot 4-large-columns
click 722 80
wait_s 1
shot 5-large-formula
key Escape
click 1103 203
wait_s 1
shot 6-large-stats
stop
