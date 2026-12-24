#!/usr/bin/env bash
# Writes the three winget manifests of a release: generate.sh <version> <sha256 of the setup> <output folder>
set -euo pipefail

version=$1
sha256=$(printf '%s' "$2" | tr '[:lower:]' '[:upper:]')
out=$3
id=Flacier.SteamCloudFileManager
repo=https://github.com/Fldicoahkiin/SteamCloudFileManager
schema=1.12.0

mkdir -p "$out"

cat > "$out/$id.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.version.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $schema
YAML

cat > "$out/$id.installer.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.installer.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $version
MinimumOSVersion: 10.0.0.0
InstallerType: inno
Scope: user
UpgradeBehavior: install
Installers:
  - Architecture: x64
    InstallerUrl: $repo/releases/download/v$version/SteamCloudFileManager-$version-windows-x86_64-setup.exe
    InstallerSha256: $sha256
ManifestType: installer
ManifestVersion: $schema
YAML

cat > "$out/$id.locale.en-US.yaml" <<YAML
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.defaultLocale.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $version
PackageLocale: en-US
Publisher: Flacier
PublisherUrl: https://github.com/Fldicoahkiin
PublisherSupportUrl: $repo/issues
PackageName: Steam Cloud File Manager
PackageUrl: $repo
License: GPL-3.0
LicenseUrl: $repo/blob/master/LICENSE
ShortDescription: See, back up, upload and delete Steam Cloud saves.
Moniker: steam-cloud-file-manager
Tags:
  - backup
  - save-files
  - steam
  - steam-cloud
ReleaseNotesUrl: $repo/releases/tag/v$version
ManifestType: defaultLocale
ManifestVersion: $schema
YAML
