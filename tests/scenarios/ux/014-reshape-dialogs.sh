# The Split, Merge and Collect dialogs (as GUI scenarios 012 and 014). Look
# for: a preview of the result; whether the dialog says what is lost (Collect
# drops columns); how the parts are named.
start messy.parquet
click 330 178
click 182 17
click 849 90
shot 1-split
key Escape
stop
start sales.parquet
click 256 178
xdotool keydown shift; xdotool mousemove 320 178 click 1; xdotool keyup shift; sleep 0.6
click 182 17
click 975 44
shot 2-merge
key Escape
click 730 178
click 263 17
shot 3-nested-tab
click 550 65
shot 4-collect
stop
