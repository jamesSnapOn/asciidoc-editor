#!/bin/sh
# Start the app bundle $1 with the bare environment that Finder gives it, and
# wait until its window has loaded a page from the app's local server.
set -eu
home=$(mktemp -d)
env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin "$1/Contents/MacOS/AsciiDoc Editor" &
app=$!
trap 'kill $app 2>/dev/null || true; rm -rf "$home"' EXIT

count=0
while [ "$count" -lt 60 ]; do
    kill -0 "$app" 2>/dev/null || { echo "The app stopped during startup." >&2; exit 1; }
    port=$(lsof -nP -a -p "$app" -iTCP -sTCP:LISTEN -Fn 2>/dev/null | sed -n 's/^n.*://p' | head -n 1)
    # The web view runs in another process, so its connection shows that macOS
    # let the window reach the server.
    if [ -n "$port" ] && lsof -nP -iTCP@127.0.0.1:"$port" -sTCP:ESTABLISHED 2>/dev/null |
        awk -v app="$app" 'NR > 1 && $2 != app { found = 1 } END { exit !found }'; then
        echo "Started: the window loaded the start screen from port $port."
        exit 0
    fi
    count=$((count + 1))
    sleep 1
done
echo "The app's window didn't load the start screen in 60 seconds." >&2
exit 1
