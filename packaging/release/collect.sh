#!/usr/bin/env bash
# Gives what desktop.yml built the names people download: collect.sh <artifacts> <output folder> <version>
# <output folder>/release is for the release, <output folder>/updates for the app's own updates.
# "x64" and not "x86_64": the updater of 1.3 picks its files by that word.
set -euo pipefail

built=$1
out=$2
version=$3
root=$(cd "$(dirname "$0")/../.." && pwd)
name=SteamCloudFileManager-$version
release=$out/release
mkdir -p "$release" "$out/updates"

[ -f "$root/.github/release-notes/$version.md" ] || { echo "There are no notes for $version" >&2; exit 1; }

# take <artifact> <pattern> <new name>: the one file of an artifact that fits.
take() {
    local found
    mapfile -t found < <(find "$built/$1" -type f -name "$2")
    [ "${#found[@]}" = 1 ] || { echo "$1 has ${#found[@]} files like $2" >&2; exit 1; }
    cp "${found[0]}" "$release/$3"
}

take app-Windows '*-setup.exe' "$name-windows-x64-setup.exe"
take app-Windows 'Steam Cloud File Manager.zip' "$name-windows-x64.zip"
take app-macOS '*.dmg' "$name-macos.dmg"
take app-Linux '*.AppImage' "$name-linux-x64.AppImage"
take app-Linux '*.deb' "$name-linux-x64.deb"
take app-Linux '*.rpm' "$name-linux-x64.rpm"
take app-Linux 'Steam Cloud File Manager.tar.gz' "$name-linux-x64.tar.gz"
take decky-plugin '*.zip' "decky-steam-cloud-saves-$version.zip"

scfm() {
    chmod +x "$built/$1/$3"
    case $2 in
        win-*) (cd "$built/$1" && zip -q - "$3") > "$release/scfm-$version-$2.zip" ;;
        *) tar -czf "$release/scfm-$version-$2.tar.gz" -C "$built/$1" "$3" ;;
    esac
}
scfm scfm-Windows win-x64 scfm.exe
scfm scfm-Linux linux-x64 scfm
scfm scfm-macOS macos scfm

# Playnite takes only versions of numbers, so test versions go without its extension.
if [[ $version != *-* ]]; then
    folder=$(mktemp -d)
    sed "s/^Version: .*/Version: $version/" "$root/integrations/playnite/extension.yaml" > "$folder/extension.yaml"
    cp "$root/integrations/playnite/SteamCloudSaves.psm1" "$root/LICENSE" "$built/scfm-Windows/scfm.exe" "$folder/"
    (cd "$folder" && zip -q - ./*) > "$release/SteamCloudSaves-$version.pext"
fi

find "$built" -type f \( -name "*-$version-*-*.tar.gz" -o -name "*-$version-*-*.zip" \) -path "$built/app-*" -exec cp {} "$out/updates/" \;
[ "$(find "$out/updates" -type f | wc -l)" -eq 4 ] || { echo "There should be four packages for updates" >&2; exit 1; }

(cd "$release" && sha256sum -- * > SHA256SUMS.txt && cat SHA256SUMS.txt)
