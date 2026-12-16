# Removes the Budgie Desktop and Startup shortcuts. Does not stop a running Budgie (use stop-budgie.ps1).
foreach ($folder in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Startup')) {
    $link = Join-Path $folder 'Budgie.lnk'
    if (Test-Path $link) { Remove-Item $link; "Removed: $link" }
}
