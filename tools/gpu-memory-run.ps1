# Runs a command and samples its GPU memory every second: dedicated (on the card) and shared
# (spilled to system RAM over PCIe). Prints the peak of each and the card total at the end.
# Usage: tools\gpu-memory-run.ps1 <exe> <args...>
param([Parameter(Mandatory)][string]$Exe, [Parameter(ValueFromRemainingArguments)][string[]]$Rest)

$out = New-TemporaryFile
$p = Start-Process -FilePath $Exe -ArgumentList $Rest -RedirectStandardOutput $out -RedirectStandardError "$out.err" -PassThru -NoNewWindow
$peakDed = 0; $peakSh = 0
while (-not $p.HasExited) {
    Start-Sleep -Milliseconds 1000
    try {
        # The process and its children (a venv python.exe hands the work to a child process).
        $ids = @($p.Id) + @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" | ForEach-Object ProcessId)
        $pattern = '(' + (($ids | ForEach-Object { "pid_$($_)_" }) -join '|') + ')'
        $s = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage', '\GPU Process Memory(*)\Shared Usage' -ErrorAction Stop).CounterSamples |
            Where-Object { $_.Path -match $pattern }
        $ded = ($s | Where-Object Path -match 'dedicated' | Measure-Object CookedValue -Sum).Sum / 1MB
        $sh = ($s | Where-Object Path -match 'shared' | Measure-Object CookedValue -Sum).Sum / 1MB
        if ($ded -gt $peakDed) { $peakDed = $ded }
        if ($sh -gt $peakSh) { $peakSh = $sh }
    } catch {}
}
Get-Content $out, "$out.err"
"peak on card: {0:N0} MB, peak spilled to system RAM: {1:N0} MB" -f $peakDed, $peakSh
Remove-Item $out, "$out.err" -ErrorAction SilentlyContinue
