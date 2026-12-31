# Silent playback check. The probe's SessionManager holds the lab mutex during rotation.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$env:CARGO_INCREMENTAL = '0'
pwsh -NoProfile -File C:\Projects\gravify-ref\tools\cargo-q.ps1 build --release -q -p gravify-engine --features silent --example playback_probe --manifest-path "$repo\Cargo.toml"
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$labRoot = Join-Path $env:LOCALAPPDATA 'GravifyLab\session-root'
$dataDir = if (Test-Path -LiteralPath "$labRoot\gravify\session.json") {
  "$labRoot\gravify"
} elseif (Test-Path -LiteralPath "$labRoot\session.json") {
  $labRoot
} else {
  # Older lab layouts kept the session in a single named subdirectory.
  $candidates = @(Get-ChildItem -LiteralPath $labRoot -Directory -Attributes !ReparsePoint |
    Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'session.json') })
  if ($candidates.Count -ne 1) { throw 'Expected one lab session directory' }
  $candidates[0].FullName
}
try {
  $env:GRAVIFY_LAB_ROOT = $labRoot
  $env:GRAVIFY_DATA_DIR = $dataDir
  $env:GRAVIFY_CACHE_DIR = "$labRoot\probe-cache"
  $env:GRAVIFY_SILENT_AUDIO = '1'
  & "$repo\target\release\examples\playback_probe.exe"
} finally {
  Remove-Item Env:\GRAVIFY_LAB_ROOT, Env:\GRAVIFY_DATA_DIR, Env:\GRAVIFY_CACHE_DIR, Env:\GRAVIFY_SILENT_AUDIO -ErrorAction SilentlyContinue
}
exit $LASTEXITCODE
