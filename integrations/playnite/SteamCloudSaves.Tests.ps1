# Invoke-Pester in Windows PowerShell 5.1, the version Playnite runs extensions with.
Import-Module "$PSScriptRoot\SteamCloudSaves.psm1" -Force

InModuleScope SteamCloudSaves {
    Describe 'Steam Cloud Saves' {
        It 'reads the answer of scfm' {
            (ConvertFrom-ScfmOutput '{"state":"done","steps":[]}').state | Should -Be 'done'
        }
        It 'fails with the reason scfm gives' {
            { ConvertFrom-ScfmOutput '{"error":"no Steam"}' } | Should -Throw 'no Steam'
        }
        It 'names the step that went wrong' {
            $operation = ConvertFrom-ScfmOutput '{"state":"partial","steps":[{"error":null},{"error":"offline"}]}'
            Get-ScfmProblem $operation | Should -Be 'offline'
        }
        It 'keeps a name with quotes and spaces as one argument' {
            ConvertTo-Argument 'a" --to cloud' | Should -Be '"a\" --to cloud"'
            ConvertTo-Argument 'ends with \' | Should -Be '"ends with \\"'
        }
        It 'knows the games of the Steam library only' {
            $steam = [PSCustomObject]@{ PluginId = [Guid]'CB91DFC9-B977-43BF-8E70-55F46E410FAB'; GameId = '480' }
            $other = [PSCustomObject]@{ PluginId = [Guid]::NewGuid(); GameId = '480' }
            Get-AppId $steam | Should -Be 480
            Get-AppId $other | Should -BeNullOrEmpty
        }
    }
}
