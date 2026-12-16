# Local addition: waits for the Budgie app (given process id) to exit, for example after Quit
# from the tray icon, then stops this folder's bundled Ollama so its model leaves GPU memory.
param([Parameter(Mandatory)][int]$AppPid)
try { Wait-Process -Id $AppPid -ErrorAction Stop } catch { }
& (Join-Path $PSScriptRoot 'stop-budgie.ps1') | Out-Null
