# M2: build the embedded Android NSH shell bundle (AndroidApp.tsx) into
# android/app/src/main/assets/nsh so Gradle packages it into the APK.
#
# Runs nsh from %TEMP% for the same reason as tools/nsh.ps1: the repository
# root .cargo/config.toml sets build.target, which breaks NSH's describe path.
# `nsh build` needs the entry path given explicitly (not the app directory that
# the App.tsx desktop entry would default to), and `nsh check` also needs the
# entry so AndroidApp.tsx is type-checked in addition to the desktop App.tsx.
param(
    [switch]$CheckOnly,
    [string]$OutDir = ""
)
$ErrorActionPreference = "Stop"

$nshDir = Split-Path -Parent $PSScriptRoot
$repoRoot = Split-Path -Parent $nshDir
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $repoRoot "android\app\src\main\assets\nsh"
}
$entry = Join-Path $nshDir "AndroidApp.tsx"
$nsh = if ($env:NSH_EXE) { $env:NSH_EXE } else { Join-Path $env:LOCALAPPDATA "nsh\bin\nsh.exe" }
if (-not (Test-Path $nsh)) {
    $cmd = Get-Command nsh -ErrorAction SilentlyContinue
    if (-not $cmd) { throw "nsh not found: install it from https://nsh.dev/docs/installation or set NSH_EXE" }
    $nsh = $cmd.Source
}

Push-Location $env:TEMP
try {
    & $nsh check $entry
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (-not $CheckOnly) {
        if (Test-Path $OutDir) { Remove-Item -Recurse -Force $OutDir }
        New-Item -ItemType Directory -Force $OutDir | Out-Null
        & $nsh build $entry --release --out $OutDir
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        Get-ChildItem $OutDir -File | Sort-Object Name | ForEach-Object {
            Write-Host ("{0}  {1} bytes" -f $_.Name, $_.Length)
        }
    }
} finally {
    Pop-Location
}
