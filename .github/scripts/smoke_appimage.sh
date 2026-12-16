#!/usr/bin/env bash
# Start the AppImage under an X server (run me inside xvfb-run), wait for the main window, keep it running for a while,
# take a screenshot and fail if the app dies, no window appears, or the screen stays blank.
# Usage: smoke_appimage.sh <AppImage> <output dir>
set -u
app="$1"; out="$2"; mkdir -p "$out"
script_dir="$(cd "$(dirname "$0")" && pwd)"
conf="$script_dir/../../src-tauri/tauri.conf.json"
title="${APP_TITLE:-$(jq -r '.app.windows[0].title // .productName // empty' "$conf" 2>/dev/null)}"
title="${title:-CoA Server Manager}"
fail() { echo "::error::AppImage smoke: $1"; echo '--- app log ---'; tail -n 80 "$out/app.log" || true; exit 1; }

"$app" >"$out/app.log" 2>&1 &
pid=$!
win=""
for i in $(seq 1 90); do
  win=$(xdotool search --onlyvisible --name "^${title}\$" 2>/dev/null | head -n 1)
  [ -n "$win" ] && break
  kill -0 "$pid" 2>/dev/null || fail "the app exited before its window appeared"
  sleep 1
done
[ -n "$win" ] || fail "no '${title}' window after 90 s"
echo "Window $win appeared after ${i} s"
xdotool getwindowgeometry "$win" || true

sleep 20 # let the webview load and render the UI
kill -0 "$pid" 2>/dev/null || fail "the app exited after its window appeared"
import -window root "$out/screen.png" || fail "could not take a screenshot"
spread=$(convert "$out/screen.png" -colorspace Gray -format '%[fx:standard_deviation]' info:)
echo "Screenshot grey-level spread: $spread"
awk -v s="$spread" 'BEGIN { exit !(s > 0.02) }' || fail "the screen looks blank (spread $spread)"

kill "$pid" 2>/dev/null; sleep 2; kill -9 "$pid" 2>/dev/null || true
echo "AppImage smoke run passed"
