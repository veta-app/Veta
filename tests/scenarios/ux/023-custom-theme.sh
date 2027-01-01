# A theme made by a user (as walnut-light.toml says: a copy in the config
# folder's themes/, renamed and changed), with only the required colours
# and a larger font, and a second theme file with mistakes. Look for: are
# the left-out colours (ribbon, borders, stripes, selection) derived so the
# app still reads well; does the larger font fit; is the broken file
# reported, and how; can the theme be found in Settings.
mkdir -p config/themes
cat > config/themes/sepia.toml <<'T'
name = "Sepia"
mode = "light"

[font]
size = 16

[colors]
background = "#f4ecd8"
text = "#3b2f20"
primary = "#8a5a2b"
success = "#5a7d2b"
warning = "#b07d1a"
danger = "#a33b2b"
T
cat > config/themes/broken.toml <<'T'
name = "Broken"
mode = "light"

[colors]
background = "#zzzzzz"
text = "dark brown"
T
cat > config/config.toml <<'T'
[appearance]
mode = "light"
light_theme = "Sepia"
T
start people.parquet sales.parquet
shot 1-sepia
click 200 300
click 918 70
shot 2-sepia-dialog
key Escape
click 362 19
click 564 70
shot 3-settings
key Escape
stop
