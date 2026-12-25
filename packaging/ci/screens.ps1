# Starts the packaged app on Windows and keeps pictures of it: screens.ps1 <exe> <output folder>
param([string]$Exe, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Mouse -MemberDefinition @'
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
'@

New-Item $Out -ItemType Directory -Force | Out-Null
$Out = Resolve-Path $Out

function Start-App {
    $script:app = Start-Process $Exe -PassThru -RedirectStandardError (Join-Path $Out 'app.log')
    foreach ($try in 1..40) {
        Start-Sleep -Milliseconds 500
        $app.Refresh()
        if ($app.HasExited) { throw "the app ended with code $($app.ExitCode)" }
        if ($app.MainWindowHandle -ne 0) { break }
    }
    if ($app.MainWindowHandle -eq 0) {
        Save-Screen '0-no-window'
        Get-Content (Join-Path $Out 'app.log') | Select-Object -First 40
        throw 'the app opened no window'
    }
    [Native.Mouse]::MoveWindow($app.MainWindowHandle, 0, 0, 1000, 700, $true) | Out-Null
    [Native.Mouse]::SetForegroundWindow($app.MainWindowHandle) | Out-Null
    Start-Sleep 6
}

function Save-Screen($name) {
    Start-Sleep 2
    $app.Refresh()
    if ($app.HasExited) { throw "the app ended with code $($app.ExitCode)" }
    $area = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $image = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $image.Save((Join-Path $Out "$name.png"))
}

function Click($x, $y) {
    [Windows.Forms.Cursor]::Position = New-Object Drawing.Point $x, $y
    [Native.Mouse]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [Native.Mouse]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

Start-App
Save-Screen '0-no-steam'
Stop-Process $app
$app.WaitForExit()

$steam = Join-Path $env:RUNNER_TEMP 'Steam'
python "$PSScriptRoot/sample_steam.py" $steam
$env:STEAM_PATH = $steam
Start-App
Save-Screen '1-first-launch'
Stop-Process $app
$app.WaitForExit()

Set-Content (Join-Path (Split-Path $Exe) 'config.toml') "[ui]`nwelcomed = true"
Start-App
Click 110 112
Save-Screen '2-files'
Click 520 260
Save-Screen '3-details'
[Windows.Forms.SendKeys]::SendWait('^,')
Save-Screen '4-settings'
[Windows.Forms.SendKeys]::SendWait('{ESC}')
Start-Sleep 1
Click 110 665
Save-Screen '5-connection'
Stop-Process $app
