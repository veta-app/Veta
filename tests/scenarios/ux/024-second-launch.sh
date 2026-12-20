# Opening files while Veta is already running (as double-clicking a file
# in the file manager does): the second launch hands its file to the open
# window and exits, so it opens as a tab there; a file already open goes
# to its tab. Look for: does the new tab show and get focus; does the
# window come to the front; nothing else appears.
start people.parquet
shot 1-first-window
timeout 20 "$VETA_BIN" sales.parquet && echo "  second launch exited: ok" || echo "  second launch exited: $?"
sleep 2
shot 2-second-file-as-tab
timeout 20 "$VETA_BIN" people.parquet && echo "  third launch exited: ok" || echo "  third launch exited: $?"
sleep 2
shot 3-first-file-again
echo "  windows: $(xdotool search --name Veta | wc -l)"
stop
