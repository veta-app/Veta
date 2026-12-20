# Keyboard only. Look for: can the table be moved through and edited
# without the mouse; does Tab go somewhere visible; does F1 list the
# shortcuts; is there a way to reach ribbon commands (filter, sort) by key;
# what Ctrl+W does with unsaved changes.
start people.parquet
key Down Down Right
shot 1-moved-to-carla
type "Carla M"
shot 2-typing
key Return
shot 3-after-enter
key F1
shot 4-shortcuts
key Escape
key Tab Tab Tab
shot 5-after-tabs
key ctrl+End
shot 6-ctrl-end
key Escape
key ctrl+End
shot 6b-escape-then-ctrl-end
key ctrl+w
shot 7-ctrl-w-unsaved
stop
