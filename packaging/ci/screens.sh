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

# A picture of nearly one color means that nothing was drawn.
shot() {
    sleep 2
    kill -0 "$app"
    import -window root "$out/$1.png"
    colors=$(identify -format '%k' "$out/$1.png")
    [ "$colors" -gt 50 ] || { echo "$1: only $colors colors"; exit 1; }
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
xdotool mousemove 150 112 click 1
shot 2-files
xdotool mousemove 500 201 click 1
shot 3-details
xdotool key ctrl+comma
shot 4-settings
xdotool key Escape
sleep 1
xdotool mousemove 145 770 click 1
shot 5-connection
kill "$app"
