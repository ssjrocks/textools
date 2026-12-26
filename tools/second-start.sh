#!/bin/bash
# Starts the program twice on a hidden screen: the second start must hand its file to the first.
# usage: tools/second-start.sh [PROGRAM]
cd "$(dirname "$0")/.." || exit 1
app=${1:-$PWD/build/app/textools}
d=$(mktemp -d); trap 'rm -rf "$d"' EXIT
mkdir -p "$d"/{run,home}; chmod 700 "$d/run"
printf 'one\n' > "$d/first.txt"; printf 'two\n' > "$d/second file.txt"
mkdir -p "$d/home/.config/Textools"; printf '[General]\nupdates=false\n' > "$d/home/.config/Textools/Textools.conf"
env -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS HOME="$d/home" XDG_RUNTIME_DIR="$d/run" TMPDIR="$d/run" XDG_CONFIG_HOME="$d/home/.config" XDG_CACHE_HOME="$d/home/.cache" XDG_DATA_HOME="$d/home/.local/share" \
  QT_QPA_PLATFORM=xcb USER=test xvfb-run -a -s "-screen 0 1400x900x24" bash -c '
  "$0" "$1/first.txt" 2>/dev/null & first=$!
  for i in $(seq 40); do xdotool search --name "first.txt - Textools" >/dev/null 2>&1 && break; sleep .1; done
  echo "windows: $(xdotool search --pid $first --name Textools | wc -l)"
  s=$(date +%s%N); "$0" "$1/second file.txt" 2>/dev/null; echo "second start ended with $? after $((($(date +%s%N)-s)/1000000)) ms"
  sleep .7
  xdotool search --pid $first --name "second file.txt - Textools" >/dev/null && echo "ok: the first window shows the second file" || echo "FAILED"
  import -window root "$2" 2>/dev/null
  w=$(xdotool search --pid $first --name "Textools" | tail -1); xdotool windowclose $w 2>/dev/null
  sleep .5; kill $first 2>/dev/null; wait $first; true
' "$app" "$d" "$PWD/build/shots/second-start.png"
cat "$d/home/.local/share/Textools/Textools/log.txt" 2>/dev/null
