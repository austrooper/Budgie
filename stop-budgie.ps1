# Stops Budgie and its bundled Ollama, but only the copies that run from this folder:
# another Budgie folder, or a system-wide Ollama, is left alone.
$root = $PSScriptRoot.TrimEnd('\') + '\'
Get-CimInstance Win32_Process |
    Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) -and
                   $_.Name -match '^(wisperclone-rs|ollama|llama-server)\.exe$' } |
    ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue; "Stopped $($_.Name) (PID $($_.ProcessId))" }
