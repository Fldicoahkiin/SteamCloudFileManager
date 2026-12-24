#!/bin/sh
# Installs Steam Cloud File Manager for this user, without root.
#   curl -fsSL https://raw.githubusercontent.com/Fldicoahkiin/SteamCloudFileManager/master/install.sh | sh
#   … | sh -s -- --uninstall
#   … | sh -s -- --version 1.3.10
set -eu

repo=Fldicoahkiin/SteamCloudFileManager
name=steam-cloud-file-manager
share=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin
program=$HOME/.local/lib/$name
launcher=$share/applications/$name.desktop
icon=$share/icons/hicolor/256x256/apps/$name.png

main() {
    version=
    while [ $# -gt 0 ]; do
        case $1 in
            --uninstall) uninstall; return ;;
            --version) version=${2:?--version needs a number}; shift ;;
            *) fail "unknown option: $1" ;;
        esac
        shift
    done

    need curl
    need tar
    [ -n "$version" ] || version=$(latest)
    case $(uname -s)-$(uname -m) in
        Linux-x86_64) install_linux ;;
        Darwin-arm64) install_macos aarch64 ;;
        Darwin-x86_64) install_macos x86_64 ;;
        *) fail "there is no build for $(uname -s) on $(uname -m)" ;;
    esac
}

latest() {
    curl -fsSL "https://api.github.com/repos/$repo/releases/latest" |
        sed -n 's/^ *"tag_name": *"v\([^"]*\)".*/\1/p' | head -n 1 | grep . ||
        fail "could not find the latest release"
}

# Downloads a file of the release into $work and compares its SHA-256.
fetch() {
    base=https://github.com/$repo/releases/download/v$version
    say "Downloading $1"
    curl -fL --progress-bar -o "$work/$1" "$base/$1"
    curl -fsSL -o "$work/SHA256SUMS.txt" "$base/SHA256SUMS.txt" ||
        fail "version $version has no checksums; use 1.3.10 or later"
    expected=$(awk -v file="$1" '$2 == file { print $1 }' "$work/SHA256SUMS.txt")
    if command -v sha256sum > /dev/null; then
        actual=$(sha256sum "$work/$1" | cut -d ' ' -f 1)
    else
        actual=$(shasum -a 256 "$work/$1" | cut -d ' ' -f 1)
    fi
    [ -n "$expected" ] && [ "$expected" = "$actual" ] || fail "the checksum of $1 does not match"
}

install_linux() {
    make_work
    archive=SteamCloudFileManager-$version-linux-x86_64.tar.gz
    fetch "$archive"
    mkdir -p "$program" "$bin" "$(dirname "$launcher")" "$(dirname "$icon")"
    tar -xzf "$work/$archive" -C "$program"
    ln -sf "$program/$name" "$bin/$name"
    curl -fsSL -o "$icon" \
        "https://raw.githubusercontent.com/$repo/v$version/assets/steam_cloud-macOS-Default-1024x1024@1x.png" || true
    cat > "$launcher" << DESKTOP
[Desktop Entry]
Type=Application
Name=Steam Cloud File Manager
Comment=See, back up, upload and delete Steam Cloud saves
Exec=$program/$name
Icon=$name
Categories=Utility;Game;
StartupWMClass=com.flacier.steamcloudfilemanager
DESKTOP
    say "Installed version $version. Start it from the application menu, or with $name."
    case :$PATH: in
        *":$bin:"*) ;;
        *) say "$bin is not in your PATH." ;;
    esac
}

install_macos() {
    make_work
    archive=SteamCloudFileManager-$version-macos-$1.tar.gz
    fetch "$archive"
    mkdir -p "$HOME/Applications" "$work/app"
    tar -xzf "$work/$archive" -C "$work/app"
    app=$(find "$work/app" -maxdepth 1 -name '*.app' | head -n 1)
    [ -n "$app" ] || fail "the download holds no app"
    target=$HOME/Applications/$(basename "$app")
    [ ! -e "$target" ] || mv "$target" "$work/earlier.app"
    mv "$app" "$target"
    say "Installed version $version in $target."
}

uninstall() {
    if [ "$(uname -s)" = Darwin ]; then
        say "Move Steam Cloud File Manager in $HOME/Applications to the Trash."
        return
    fi
    # `:?` stops the script instead of removing from the root when a variable is empty.
    rm -rf "${HOME:?}/.local/lib/${name:?}"
    rm -f "${HOME:?}/.local/bin/${name:?}" "${launcher:?}" "${icon:?}"
    say "Removed. Backups and settings are still in $share/SteamCloudFileManager and $HOME/.config/SteamCloudFileManager."
}

make_work() {
    work=$(mktemp -d)
    trap 'rm -rf "${work:?}"' EXIT
}

need() {
    command -v "$1" > /dev/null || fail "$1 is needed"
}

say() {
    printf '%s\n' "$1"
}

fail() {
    printf 'install.sh: %s\n' "$1" >&2
    exit 1
}

main "$@"
