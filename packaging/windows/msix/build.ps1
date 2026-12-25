# Makes an unsigned MSIX from the packaged app; the Microsoft Store signs it.
# Name, Publisher and PublisherName come from the app's identity page in Partner Center.
param(
    [Parameter(Mandatory)] [string]$Source,
    [Parameter(Mandatory)] [string]$Version,
    [Parameter(Mandatory)] [string]$Out,
    [string]$Name = 'Flacier.SteamCloudFileManager',
    [string]$Publisher = 'CN=Flacier',
    [string]$PublisherName = 'Flacier'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$folder = Join-Path ([IO.Path]::GetTempPath()) "msix-$([Guid]::NewGuid())"
Copy-Item $Source $folder -Recurse
$executable = @(Get-ChildItem $folder -Filter *.exe)
if ($executable.Count -ne 1) { throw "expected one program in $Source, found $($executable.Count)" }

$images = New-Item (Join-Path $folder 'Images') -ItemType Directory
$icon = New-Object Drawing.Icon (Join-Path $PSScriptRoot '..\..\..\assets\app_icon.ico'), 256, 256
$picture = $icon.ToBitmap()
foreach ($image in @(
        @('StoreLogo', 50), @('Square150x150Logo', 150), @('Square150x150Logo.scale-200', 300),
        @('Square44x44Logo', 44), @('Square44x44Logo.scale-200', 88),
        @('Square44x44Logo.targetsize-24_altform-unplated', 24),
        @('Square44x44Logo.targetsize-32_altform-unplated', 32),
        @('Square44x44Logo.targetsize-48_altform-unplated', 48),
        @('Square44x44Logo.targetsize-256_altform-unplated', 256))) {
    $canvas = New-Object Drawing.Bitmap $image[1], $image[1]
    $graphics = [Drawing.Graphics]::FromImage($canvas)
    $graphics.InterpolationMode = 'HighQualityBicubic'
    $graphics.DrawImage($picture, 0, 0, $image[1], $image[1])
    $canvas.Save((Join-Path $images "$($image[0]).png"), [Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $canvas.Dispose()
}

# The Store keeps the last of the four numbers for itself.
$values = @{
    Name = $Name; Publisher = $Publisher; PublisherName = $PublisherName
    Version = "$Version.0"; Executable = $executable[0].Name
}
$manifest = Get-Content (Join-Path $PSScriptRoot 'AppxManifest.xml') -Raw
foreach ($key in $values.Keys) {
    $manifest = $manifest.Replace("@$key@", [Security.SecurityElement]::Escape($values[$key]))
}
Set-Content (Join-Path $folder 'AppxManifest.xml') $manifest -Encoding utf8

$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64" | Sort-Object { [version]$_.Parent.Name } | Select-Object -Last 1
Push-Location $folder
& "$kit\makepri.exe" createconfig /cf priconfig.xml /dq en-US /o | Out-Null
& "$kit\makepri.exe" new /pr . /cf priconfig.xml /mn AppxManifest.xml /of resources.pri /o | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'the resource index was not made' }
Remove-Item priconfig.xml
Pop-Location
& "$kit\makeappx.exe" pack /d $folder /p $Out /o
if ($LASTEXITCODE -ne 0) { throw 'the package was not made' }
