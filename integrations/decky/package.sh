#!/usr/bin/env bash
# Makes the zip that Decky installs: package.sh <scfm for Linux> <version> <output zip>
set -euo pipefail

scfm=$(realpath "$1")
version=$2
out=$(realpath -m "$3" 2>/dev/null || echo "$PWD/$3")
cd "$(dirname "$0")"
folder=$(mktemp -d)/steam-cloud-saves

mkdir -p "$folder/bin" "$folder/dist"
cp main.py scfm.py plugin.json ../../LICENSE "$folder/"
sed -E "s/(\"version\": )\"[^\"]*\"/\1\"$version\"/" package.json > "$folder/package.json"
cp dist/index.js "$folder/dist/"
install -m 755 "$scfm" "$folder/bin/scfm"
(cd "$(dirname "$folder")" && zip -qr "$out" "$(basename "$folder")")
