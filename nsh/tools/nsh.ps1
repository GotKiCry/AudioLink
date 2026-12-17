# Runs the NSH CLI against this prototype from a directory outside the AudioLink
# repository. The repo root .cargo/config.toml sets build.target, which makes
# Cargo place NSH's describe binary under target/<triple>/; NSH expects it
# directly under target/. Invoking nsh with the app path from outside the repo
# avoids that Cargo config without touching the product build configuration.
param(
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$NshArgs
)
$ErrorActionPreference = "Stop"
$app = Split-Path -Parent $PSScriptRoot
$nsh = if ($env:NSH_EXE) { $env:NSH_EXE } else { Join-Path $env:LOCALAPPDATA "nsh\bin\nsh.exe" }
if (-not (Test-Path $nsh)) {
  $cmd = Get-Command nsh -ErrorAction SilentlyContinue
  if (-not $cmd) { throw "nsh not found: install it from https://nsh.dev/docs/installation or set NSH_EXE" }
  $nsh = $cmd.Source
}
if ($NshArgs.Count -eq 0) { $NshArgs = @("--help") }
# NSH resolves its default .nsh/out relative to the current directory; keep the
# package output inside the app even though nsh itself runs from %TEMP%.
if ($NshArgs[0] -eq "package" -and ($NshArgs -notcontains "--out")) {
  $NshArgs = @($NshArgs[0], "--out", (Join-Path $app ".nsh\out")) + $NshArgs[1..($NshArgs.Count - 1)]
}
Push-Location $env:TEMP
try {
  & $nsh @NshArgs $app
  exit $LASTEXITCODE
} finally {
  Pop-Location
}
