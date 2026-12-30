# Builds while the program is running. Windows locks the file of a running
# program, but it can be renamed.
# Windows that are open keep the version they have until they are opened again.
$ErrorActionPreference = 'Stop'
$name = (Split-Path $PSScriptRoot -Leaf).ToLower()
$dir = Join-Path $PSScriptRoot 'target\release'
$exe = Join-Path $dir "$name.exe"
# Leftovers of earlier builds that nothing uses any more.
Get-ChildItem $dir -Filter "$name-old*.exe" -ErrorAction SilentlyContinue | ForEach-Object { try { Remove-Item $_.FullName } catch {} }
$old = $null
if (Test-Path $exe) {
    $old = Join-Path $dir "$name-old-$([DateTime]::Now.ToString('HHmmss')).exe"
    Move-Item $exe $old
}
$ErrorActionPreference = 'Continue'
& (Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe') build --release --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml')
$ok = $LASTEXITCODE -eq 0
# A failed build leaves everything as it was.
if ($old -and -not (Test-Path $exe)) { Move-Item $old $exe }
if (-not $ok) { Write-Host "$name could not be built. The version from before stays."; exit 1 }
Write-Host "$name is built."
