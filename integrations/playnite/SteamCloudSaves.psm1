# Backs up a Steam game's cloud saves before and after it runs, and restores one from the game's menu.
# Needs scfm.exe beside this file, or in PATH.

$SteamLibrary = [Guid]'CB91DFC9-B977-43BF-8E70-55F46E410FAB'
# A backup must not keep a game from starting for longer than this.
$StartTimeout = 20000
$Timeout = 300000

function Get-Scfm {
    $beside = Join-Path $PSScriptRoot 'scfm.exe'
    if (Test-Path -LiteralPath $beside) { return $beside }
    $found = Get-Command 'scfm.exe' -ErrorAction SilentlyContinue
    if ($found) { return $found.Source }
    throw 'scfm.exe was not found. Put it in the extension folder, or in a folder of PATH.'
}

# Runs scfm and gives its JSON. Playnite works in the game's folder, whose name PowerShell
# could read as a pattern, so this starts the process through .NET.
function Invoke-Scfm {
    param([string]$Arguments, [int]$Milliseconds = $Timeout)
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = Get-Scfm
    $start.Arguments = "--json $Arguments"
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $process = [System.Diagnostics.Process]::Start($start)
    $output = $process.StandardOutput.ReadToEndAsync()
    if (-not $process.WaitForExit($Milliseconds)) {
        $process.Kill()
        throw "scfm did not finish in $($Milliseconds / 1000) seconds."
    }
    $answer = ConvertFrom-ScfmOutput $output.Result
    return $answer
}

# One argument of a Windows command line. PowerShell 5.1 has no ProcessStartInfo.ArgumentList.
function ConvertTo-Argument {
    param([string]$Text)
    # Backslashes count double only before a quote, the closing one included.
    $escaped = $Text -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function ConvertFrom-ScfmOutput {
    param([string]$Text)
    if (-not $Text) { throw 'scfm gave no answer.' }
    $answer = $Text | ConvertFrom-Json
    $names = @($answer.PSObject.Properties.Name)
    if (($names -contains 'error') -and ($names -notcontains 'state')) { throw $answer.error }
    return $answer
}

# Why an operation is not done; nothing when it is.
function Get-ScfmProblem {
    param($Operation)
    if ($Operation.state -eq 'done') { return $null }
    $reason = @($Operation.steps | Where-Object { $_.error } | ForEach-Object { $_.error })[0]
    if ($reason) { return $reason }
    return $Operation.state
}

# The Steam App ID of a game; nothing for games of other libraries.
function Get-AppId {
    param($Game)
    $id = 0
    if ($Game.PluginId -eq $SteamLibrary -and [uint32]::TryParse($Game.GameId, [ref]$id)) { return $id }
    return $null
}

function Backup-Quietly {
    param($Game, [int]$Milliseconds)
    $id = Get-AppId $Game
    if (-not $id) { return }
    try {
        $problem = Get-ScfmProblem (Invoke-Scfm "snapshot $id --automatic" $Milliseconds)
        if ($problem) { $__logger.Warn("Backup of $($Game.Name): $problem") }
    }
    catch {
        $__logger.Error("Backup of $($Game.Name): $_")
    }
}

function OnGameStarting {
    param($eventArgs)
    Backup-Quietly $eventArgs.Game $StartTimeout
}

function OnGameStopped {
    param($eventArgs)
    Backup-Quietly $eventArgs.Game $Timeout
}

function GetGameMenuItems {
    param($menuArgs)
    if (@($menuArgs.Games).Count -ne 1 -or -not (Get-AppId $menuArgs.Games[0])) { return }
    foreach ($entry in @(@('Back up saves', 'Backup-FromMenu'), @('Restore saves...', 'Restore-FromMenu'))) {
        $item = New-Object Playnite.SDK.Plugins.ScriptGameMenuItem
        $item.Description = $entry[0]
        $item.FunctionName = $entry[1]
        $item.MenuSection = 'Steam Cloud Saves'
        $item
    }
}

function Backup-FromMenu {
    param($actionArgs)
    $game = $actionArgs.Games[0]
    try {
        $problem = Get-ScfmProblem (Invoke-Scfm "snapshot $(Get-AppId $game)")
        if ($problem) { throw $problem }
        $PlayniteApi.Dialogs.ShowMessage('The saves are backed up.', $game.Name) | Out-Null
    }
    catch {
        $PlayniteApi.Dialogs.ShowErrorMessage("$_", $game.Name) | Out-Null
    }
}

function Restore-FromMenu {
    param($actionArgs)
    $game = $actionArgs.Games[0]
    try {
        $id = Get-AppId $game
        $snapshots = @(Invoke-Scfm "snapshots $id")
        if ($snapshots.Count -eq 0) {
            $PlayniteApi.Dialogs.ShowMessage('There are no backups yet.', $game.Name) | Out-Null
            return
        }
        $options = New-Object 'System.Collections.Generic.List[Playnite.SDK.GenericItemOption]'
        foreach ($snapshot in $snapshots) {
            $time = [DateTimeOffset]::Parse($snapshot.created_at).LocalDateTime
            $options.Add((New-Object Playnite.SDK.GenericItemOption($time.ToString('g'), $snapshot.name)))
        }
        $find = [Func[string, System.Collections.Generic.List[Playnite.SDK.GenericItemOption]]] { param($text) $options }
        $picked = $PlayniteApi.Dialogs.ChooseItemWithSearch($options, $find, '', 'Restore which backup?')
        if (-not $picked) { return }
        $text = "Go back to $($picked.Name)?`nThe saves on this computer are backed up first, then replaced. Quit the game before you continue."
        $answer = $PlayniteApi.Dialogs.ShowMessage($text, $game.Name, [System.Windows.MessageBoxButton]::YesNo)
        if ($answer -ne [System.Windows.MessageBoxResult]::Yes) { return }
        $result = Invoke-Scfm "restore --yes -- $id $(ConvertTo-Argument $picked.Description)"
        $problem = if ($result.state) { Get-ScfmProblem $result } else { $null }
        if ($problem) { throw $problem }
        $PlayniteApi.Dialogs.ShowMessage('The saves are restored.', $game.Name) | Out-Null
    }
    catch {
        $PlayniteApi.Dialogs.ShowErrorMessage("$_", $game.Name) | Out-Null
    }
}

Export-ModuleMember -Function OnGameStarting, OnGameStopped, GetGameMenuItems, Backup-FromMenu, Restore-FromMenu
