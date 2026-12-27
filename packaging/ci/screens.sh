#!/usr/bin/env bash
# Starts the installed app on a virtual screen as large as a Steam Deck's and keeps pictures of it: screens.sh <output folder>
# Needs xvfb, openbox, dbus-x11, xdotool and imagemagick.
set -euo pipefail

if [ -z "${DISPLAY:-}" ]; then
    exec xvfb-run -a -s '-screen 0 1280x800x24' dbus-run-session -- "$0" "$@"
fi

mkdir -p "$1"
out=$(realpath "$1")
here=$(realpath "$(dirname "$0")")
HOME=$(mktemp -d)
export HOME GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none
openbox &
sleep 2

start() {
    SteamCloudFileManager > "$out/app.log" 2>&1 &
    app=$!
    xdotool search --sync --onlyvisible --name 'Steam Cloud File Manager' > /dev/null
    sleep 6
}

# A picture of nearly one color means that nothing was drawn, and one like the last that a click missed.
last=
shot() {
    sleep 2
    kill -0 "$app"
    import -window root "$out/$1.png"
    colors=$(identify -format '%k' "$out/$1.png")
    [ "$colors" -gt 50 ] || { echo "$1: only $colors colors"; exit 1; }
    if [ -n "$last" ] && cmp -s <(convert "$last" rgb:-) <(convert "$out/$1.png" rgb:-); then
        echo "$1: nothing changed on the screen"
        exit 1
    fi
    last="$out/$1.png"
}

stop() {
    kill "$app"
    wait "$app" || true
}

start
shot 0-no-steam
stop

python3 "$here/sample_steam.py" "$HOME/.local/share/Steam"
start
shot 1-first-launch
stop

mkdir -p "$HOME/.config/SteamCloudFileManager"
printf '[ui]\nwelcomed = true\n' > "$HOME/.config/SteamCloudFileManager/config.toml"
start
shot 2-overview
xdotool mousemove 65 24 click 1
shot 3-menu
xdotool key Escape
sleep 1
xdotool mousemove 150 150 click 1
shot 4-files
# The first file, below its folder.
xdotool mousemove 500 287 click 1
shot 5-details
xdotool key ctrl+comma
shot 6-settings
xdotool key Escape
sleep 1
xdotool mousemove 145 770 click 1
shot 7-connection
kill "$app"
