# Installs the package with a certificate made for this computer, and checks what the app may do from inside it.
# For Windows PowerShell: the modules for certificates and packages belong to it.
param([Parameter(Mandatory)] [string]$Package, [Parameter(Mandatory)] [string]$Out)
$ErrorActionPreference = 'Stop'
New-Item $Out -ItemType Directory -Force | Out-Null

$certificate = New-SelfSignedCertificate -Type Custom -Subject 'CN=Flacier' -KeyUsage DigitalSignature `
    -CertStoreLocation Cert:\CurrentUser\My -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
$file = Join-Path $env:RUNNER_TEMP 'test.cer'
Export-Certificate -Cert $certificate -FilePath $file | Out-Null
Import-Certificate -FilePath $file -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64" | Sort-Object { [version]$_.Parent.Name } | Select-Object -Last 1
& "$kit\signtool.exe" sign /fd SHA256 /sha1 $certificate.Thumbprint $Package
if ($LASTEXITCODE -ne 0) { throw 'not signed' }

$steam = Join-Path $env:RUNNER_TEMP 'Steam'
python "$PSScriptRoot/../../ci/sample_steam.py" $steam
New-Item HKCU:\Software\Valve\Steam -Force | Out-Null
Set-ItemProperty HKCU:\Software\Valve\Steam InstallPath $steam

Add-AppxPackage $Package
$installed = Get-AppxPackage Flacier.SteamCloudFileManager
if (-not $installed) { throw 'not installed' }

# From inside the package: settings go where every copy of the app looks for them, and Steam's folder can be written.
$settings = "$env:LOCALAPPDATA\SteamCloudFileManager"
New-Item $settings -ItemType Directory -Force | Out-Null
$script = Join-Path $env:RUNNER_TEMP 'inside.cmd'
Set-Content $script "@echo inside> `"$settings\inside.txt`"`r`n@echo inside> `"$steam\inside.txt`"" -Encoding ascii
Invoke-CommandInDesktopPackage -PackageFamilyName $installed.PackageFamilyName -AppId App -Command cmd.exe -Args "/c `"$script`"" -PreventBreakaway
Start-Sleep 5
foreach ($path in "$settings\inside.txt", "$steam\inside.txt") {
    if (-not (Test-Path $path)) { throw "written elsewhere: $path" }
}

Start-Process "shell:AppsFolder\$($installed.PackageFamilyName)!App"
Start-Sleep 15
$app = Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($installed.InstallLocation) }
if (-not $app) { throw 'the app does not run' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$image = New-Object Drawing.Bitmap $area.Width, $area.Height
[Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
$image.Save((Join-Path $Out 'store-package.png'))
if (-not (Test-Path "$settings\config.toml")) { throw 'the app did not keep its settings' }

$app | Stop-Process
Remove-AppxPackage $installed.PackageFullName
if (-not (Test-Path "$settings\inside.txt")) { throw 'uninstalling took the settings along' }
