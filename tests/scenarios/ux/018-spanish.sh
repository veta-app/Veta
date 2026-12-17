# The app in Spanish: Settings → language, then the ribbon, a dialog and
# a message. Look for: untranslated text, cut labels, wording (#343,
# #344).
start sales.parquet
click 332 17
shot 1-view-tab
click 502 60
shot 2-settings
click 685 182
shot 3-languages
click 646 238
shot 4-spanish-settings
click 848 694
shot 5-spanish-view
click 40 17
shot 6-spanish-home
click 255 221
click 941 60
shot 7-spanish-filter
type zz
key Return
wait_s 1
shot 8-spanish-filtered
click 925 178
shot 8b-filter-cleared
click 182 17
click 614 60
type '[qty] * '
wait_s 1
shot 9-spanish-formula-error
stop
