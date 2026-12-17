# Writer Settings on a nested file (how are struct, list and map columns
# listed? see #347), then Export to JSON lines; CSV with nested columns: #348.
start nested.parquet
click 319 67
wait_s 1
shot 1-writer-nested
xdotool mousemove 630 450 click --repeat 8 --delay 100 5; sleep 0.6
shot 1b-writer-nested-end
key Escape
click 435 67
shot 2-export
click 700 303
shot 3-export-formats
stop
