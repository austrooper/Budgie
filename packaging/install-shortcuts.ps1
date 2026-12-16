# Adds "Budgie" shortcuts to the Desktop (start by hand) and the Startup folder (start at sign-in).
# Both run start-budgie.ps1 with no window. Undo with uninstall-shortcuts.ps1.
$root = $PSScriptRoot
$shell = New-Object -ComObject WScript.Shell
foreach ($folder in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Startup')) {
    $link = Join-Path $folder 'Budgie.lnk'
    $s = $shell.CreateShortcut($link)
    $s.TargetPath = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $s.Arguments = ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{0}"' -f (Join-Path $root 'start-budgie.ps1'))
    $s.WorkingDirectory = $root
    $s.WindowStyle = 7
    $s.IconLocation = (Join-Path $root 'budgie.ico') + ',0'
    $s.Description = 'Budgie push-to-talk dictation'
    $s.Save()
    "Installed: $link"
}
"Log: $(Join-Path $env:LOCALAPPDATA 'wisperclone-rs\wisperclone-rs.log')"
