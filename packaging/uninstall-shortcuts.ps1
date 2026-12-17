# Removes the Budgie shortcuts from the Desktop, Start menu and Startup folder.
# Does not stop a running Budgie (use stop-budgie.ps1), and does not remove a taskbar pin (unpin by hand).
foreach ($folder in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Startup')) {
    foreach ($name in 'Budgie.lnk', 'Budgie - Stop (game mode).lnk') {
        $link = Join-Path $folder $name
        if (Test-Path $link) { Remove-Item $link; "Removed: $link" }
    }
}
