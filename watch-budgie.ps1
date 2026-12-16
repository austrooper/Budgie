# Local addition: frees GPU memory after Budgie quits (tray -> Quit) by stopping this folder's bundled
# Ollama. Budgie restarts itself (for example after Settings are saved) by starting a new copy and
# closing the old one, so this waits until no copy of the app from this folder has run for 15 s.
# It never stops the app itself.
param([Parameter(Mandatory)][int]$AppPid)
$root = $PSScriptRoot.TrimEnd('\') + '\'
$exe = Join-Path $root 'wisperclone-rs.exe'
try { Wait-Process -Id $AppPid -ErrorAction Stop } catch { }
$goneSince = $null
while ($true) {
    $app = Get-CimInstance Win32_Process -Filter "Name='wisperclone-rs.exe'" |
        Where-Object { $_.ExecutablePath -eq $exe }
    if ($app) { $goneSince = $null }
    elseif (-not $goneSince) { $goneSince = Get-Date }
    elseif (((Get-Date) - $goneSince).TotalSeconds -ge 15) { break }
    Start-Sleep -Seconds 2
}
Get-CimInstance Win32_Process |
    Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) -and
                   $_.Name -match '^(ollama|llama-server)\.exe$' } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
