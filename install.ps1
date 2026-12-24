# Installs Steam Cloud File Manager for this user, without administrator rights.
#   irm https://raw.githubusercontent.com/Fldicoahkiin/SteamCloudFileManager/master/install.ps1 | iex
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repo = 'Fldicoahkiin/SteamCloudFileManager'
$release = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -UseBasicParsing
$version = $release.tag_name.TrimStart('v')
$name = "SteamCloudFileManager-$version-windows-x86_64-setup.exe"
$base = "https://github.com/$repo/releases/download/v$version"
$work = (New-Item (Join-Path ([IO.Path]::GetTempPath()) "scfm-$([Guid]::NewGuid())") -ItemType Directory).FullName

Write-Host "Downloading $name"
$setup = Join-Path $work $name
Invoke-WebRequest "$base/$name" -OutFile $setup -UseBasicParsing
$sums = (Invoke-WebRequest "$base/SHA256SUMS.txt" -UseBasicParsing).Content
if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
$line = $sums -split "`n" | Where-Object { $_ -match "\s$([Regex]::Escape($name))\s*$" } | Select-Object -First 1
$expected = "$line".Split(' ')[0]
$actual = (Get-FileHash $setup -Algorithm SHA256).Hash
if (-not $expected -or $expected -ne $actual) { throw "The checksum of $name does not match." }

$process = Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
if ($process.ExitCode -ne 0) { throw "The setup ended with code $($process.ExitCode)." }
Write-Host "Installed version $version. Start it from the Start menu; uninstall it in Settings > Apps."
