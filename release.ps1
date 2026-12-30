# Signs a release, so that every Script out there accepts it as an update.
# The secret key stays on this computer.
#
#   .\release.ps1 <the script.exe downloaded from the draft on GitHub>
#
# Writes update.txt next to it, which goes into the same draft.
param(
    [Parameter(Mandatory)][string]$Program,
    [string]$Key = (Join-Path $env:USERPROFILE 'grimoire-update.key')
)
$ErrorActionPreference = 'Stop'
$Program = (Resolve-Path -LiteralPath $Program).Path
if ((Split-Path $Program -Leaf) -ne 'script.exe') { throw "The file has to be called script.exe, not $(Split-Path $Program -Leaf)." }
if (-not (Test-Path -LiteralPath $Key)) { throw "There is no key at $Key. Use -Key to say where it is." }

$version = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\Cargo.toml"), '(?m)^version = "([0-9.]+)"').Groups[1].Value
$public = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\src\updates.rs"), 'const KEY: &str = "([0-9a-f]{128})"').Groups[1].Value
# The key file begins with the public half.
if (-not $public -or -not [IO.File]::ReadAllText($Key).StartsWith($public)) { throw 'This key does not belong to the public key in src\updates.rs.' }
# A download from an earlier release would be offered as an update forever.
$inside = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($Program))
if (-not $inside.Contains("Version $version")) { throw "This program is not version $version, which Cargo.toml says." }
if (-not $inside.Contains($public)) { throw 'This program has another public key, so it could not be updated later.' }

$ErrorActionPreference = 'Continue'
& (Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe') run --quiet --manifest-path (Join-Path $PSScriptRoot '..\common\Cargo.toml') -p update --bin sign -- $Key $Program $version
if ($LASTEXITCODE -ne 0) { Write-Host 'Nothing was signed.'; exit 1 }
Write-Host "SHA-256 of the program, which GitHub shows next to it as well:"
Write-Host (Get-FileHash -LiteralPath $Program).Hash.ToLower()
