# Joins the downloaded budgie-<version>.zip.001, .002, ... back into one zip and checks it.
# Run in the folder holding the parts:  powershell -ExecutionPolicy Bypass -File join-parts.ps1
$ErrorActionPreference = 'Stop'
$parts = Get-ChildItem -Filter 'budgie-*.zip.0*' | Sort-Object Name
if (-not $parts) { throw "No budgie-*.zip.001 parts in $PWD" }
$zip = Join-Path $PWD ($parts[0].Name -replace '\.\d{3}$', '')
$out = [IO.File]::Create($zip)
try { foreach ($p in $parts) { $in = [IO.File]::OpenRead($p.FullName); try { $in.CopyTo($out) } finally { $in.Close() } } }
finally { $out.Close() }
"Joined $($parts.Count) parts into $zip"
$sums = Join-Path $PWD 'SHA256SUMS.txt'
if (Test-Path $sums) {
    $want = (Get-Content $sums | Where-Object { $_ -match [regex]::Escape((Split-Path $zip -Leaf)) + '$' }) -split '\s+' | Select-Object -First 1
    $got = (Get-FileHash $zip -Algorithm SHA256).Hash
    if ($want -and $got -ieq $want) { "Checksum OK" } else { throw "Checksum mismatch: expected $want, got $got. Download the parts again." }
}
