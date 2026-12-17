# Packages the Windows NSH app, adding a per-user Inno Setup 6 install to PATH
# when ISCC.exe is not already on PATH. NSH 0.10.0 compiles the generated
# AppId `.iss` into `<Name>-setup.exe` when it can find ISCC.exe; without it
# only the unpacked directory, zip and `.iss` are written.
#
# Examples:
#   pwsh nsh/tools/package-windows.ps1
#   pwsh nsh/tools/package-windows.ps1 -AppVersion 0.1.1 -Build 2 -OutDir target/evidence/nsh-m3/out-0.1.1
param(
  [string]$AppVersion = "",
  [string]$Build = "",
  [string]$OutDir = "",
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$Extra
)
$ErrorActionPreference = "Stop"

$iscc = Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"
if ((Test-Path $iscc) -and -not (Get-Command ISCC.exe -ErrorAction SilentlyContinue)) {
  $env:PATH = (Split-Path -Parent $iscc) + ";" + $env:PATH
}
$wrapper = Join-Path $PSScriptRoot "nsh.ps1"
$nsh = if ($env:NSH_EXE) { $env:NSH_EXE } else { Join-Path $env:LOCALAPPDATA "nsh\bin\nsh.exe" }
if (-not (Test-Path $nsh)) {
  $cmd = Get-Command nsh -ErrorAction SilentlyContinue
  if (-not $cmd) { throw "nsh not found: install it from https://nsh.dev/docs/installation or set NSH_EXE" }
  $nsh = $cmd.Source
}
$app = Split-Path -Parent $PSScriptRoot
$nshArgs = @("package", "--target", "windows")
if ($AppVersion) { $nshArgs += @("--app-version", $AppVersion) }
if ($Build) { $nshArgs += @("--build", $Build) }
if ($OutDir) {
  $resolvedOut = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path (Get-Location) $OutDir }
  $nshArgs += @("--out", $resolvedOut)
} else {
  $nshArgs += @("--out", (Join-Path $app ".nsh\out"))
}
if ($Extra -and $Extra.Count -gt 0) { $nshArgs += $Extra }
$nshArgs += $app
Push-Location $env:TEMP
try {
  & $nsh @nshArgs
  exit $LASTEXITCODE
} finally {
  Pop-Location
}
