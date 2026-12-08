# PowerShell completion for killport.
#
# Dot-source this file from your profile so the completer is registered in
# every session, for example:
#   . "$HOME\Documents\PowerShell\completions\killport.ps1"

Register-ArgumentCompleter -Native -CommandName killport -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $options = @(
        '-n',
        '--dry-run',
        '--json',
        '--list',
        '-q',
        '--quiet',
        '--skip-protected',
        '--timeout',
        '-h',
        '--help',
        '-V',
        '--version'
    )

    $options |
        Where-Object { $_ -like "$wordToComplete*" } |
        ForEach-Object {
            [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterName', $_)
        }
}
