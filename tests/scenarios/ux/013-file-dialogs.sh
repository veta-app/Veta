# The Metadata and Writer Settings dialogs (as GUI scenario 015). Look for:
# are Parquet terms explained; can a column's settings be found; what the
# defaults row means.
start people.parquet
click 292 44
shot 1-metadata
key Escape
click 310 67
shot 2-writer-settings
xdotool mousemove 1018 279; sleep 1.5
shot 3-hover-bloom
click 434 342
shot 4-compression-list
stop
