# A JSON file whose texts look like dates. Look for: is it plain why the
# dialog opened and which columns it is about; can one be kept as text; do
# nested columns read as something not to change here; the step afterwards.
start signups.ndjson
wait_s 1
shot 1-dates-dialog
click 890 248
wait_s 1
shot 2-types-offered
click 890 477
click 992 693
wait_s 1
shot 3-imported
stop
