# Adds the Budgie shortcuts. Undo with uninstall-shortcuts.ps1.
#   "Budgie"                     Desktop, Start menu and Startup folder (so it starts at sign-in)
#   "Budgie - Stop (game mode)"  Desktop and Start menu: stops Budgie and frees its GPU memory
# All run their script with no window. Windows does not let a script pin to the taskbar: pin from the
# Start menu by hand (Start, type Budgie, right-click, Pin to taskbar).
$root = $PSScriptRoot
$shell = New-Object -ComObject WScript.Shell
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$desktop = [Environment]::GetFolderPath('Desktop')
$startMenu = [Environment]::GetFolderPath('Programs')
$startup = [Environment]::GetFolderPath('Startup')
$links = @(
    @{ Name = 'Budgie'; Script = 'start-budgie.ps1'; Text = 'Budgie push-to-talk dictation'; Folders = @($desktop, $startMenu, $startup) },
    @{ Name = 'Budgie - Stop (game mode)'; Script = 'stop-budgie.ps1'; Text = 'Stop Budgie and free its graphics memory'; Folders = @($desktop, $startMenu) }
)
foreach ($l in $links) {
    foreach ($folder in $l.Folders) {
        $link = Join-Path $folder ($l.Name + '.lnk')
        $s = $shell.CreateShortcut($link)
        $s.TargetPath = $ps
        $s.Arguments = ('-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{0}"' -f (Join-Path $root $l.Script))
        $s.WorkingDirectory = $root
        $s.WindowStyle = 7
        $s.IconLocation = (Join-Path $root 'budgie.ico') + ',0'
        $s.Description = $l.Text
        $s.Save()
        "Installed: $link"
    }
}
"Log: $(Join-Path $env:LOCALAPPDATA 'wisperclone-rs\wisperclone-rs.log')"
