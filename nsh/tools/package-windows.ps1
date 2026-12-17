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
  $resolvedOut = Join-Path $app ".nsh\out"
  $nshArgs += @("--out", $resolvedOut)
}
if ($Extra -and $Extra.Count -gt 0) { $nshArgs += $Extra }
$nshArgs += $app
Push-Location $env:TEMP
try {
  & $nsh @nshArgs
  $code = $LASTEXITCODE
} finally {
  Pop-Location
}
if ($code -ne 0) { exit $code }

# NSH 0.10.0's generated Inno script only deletes files it installed, and the
# updater only retries removing `.nsh-updater-old-*` during a later update
# check. Patch the generated script so reinstall/uninstall also clean stale
# updater backups in the app directory, then recompile the setup executable
# when ISCC is available (nsh package compiled the unpatched script first).
$iss = Get-ChildItem -Path $resolvedOut -Filter "*.iss" -File -ErrorAction SilentlyContinue |
  Sort-Object LastWriteTime -Descending |
  Select-Object -First 1
if (-not $iss) {
  Write-Warning "package-windows: no generated .iss found in $resolvedOut; skipped updater-backup uninstall cleanup patch"
  exit 0
}
$script = Get-Content -Path $iss.FullName -Raw
$patched = $false
if ($script -notmatch '\.nsh-updater-old-\*') {
  $nl = if ($script.Contains("`r`n")) { "`r`n" } else { "`n" }
  $deleteLine = "Type: files; Name: `"{app}\.nsh-updater-old-*`""
  if ($script -match '(?m)^\[InstallDelete\]') {
    $installIndex = $script.IndexOf("[InstallDelete]")
    if ($installIndex -ge 0) {
      $script = $script.Insert($installIndex + "[InstallDelete]".Length, "$nl$deleteLine")
    }
  }
  $uninstallSection = "[UninstallDelete]${nl}${deleteLine}${nl}${nl}"
  $codeIndex = $script.IndexOf("[Code]")
  if ($codeIndex -ge 0) {
    $script = $script.Insert($codeIndex, $uninstallSection)
  } else {
    $script = $script.TrimEnd() + $nl + $nl + $uninstallSection.TrimEnd() + $nl
  }
  $patched = $true
}
# Inno Setup 6.7.3 的 [UninstallDelete] 通配符在本机实测未删除用户后加的
# `.nsh-updater-old-*` 文件（uninstaller 日志无该条目）；同一目录的 Pascal Script
# 用 FindFirst/FindNext 逐个删除只匹配本应用保留前缀的普通文件，作为可靠兜底。
if ($script -notmatch 'NshDeleteUpdaterBackups') {
  $nl = if ($script.Contains("`r`n")) { "`r`n" } else { "`n" }
  $helper = @(
    "procedure NshDeleteUpdaterBackups;",
    "var",
    "  FindRec: TFindRec;",
    "  Name: String;",
    "begin",
    "  if FindFirst(ExpandConstant('{app}\*'), FindRec) then",
    "  begin",
    "    try",
    "      repeat",
    "        if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) = 0 then",
    "        begin",
    "          Name := FindRec.Name;",
    "          if (Length(Name) > 17) and (CompareText(Copy(Name, 1, 17), '.nsh-updater-old-') = 0) then",
    "          begin",
    "            if DeleteFile(ExpandConstant('{app}\') + Name) then",
    "              Log('NshDeleteUpdaterBackups: deleted ' + Name)",
    "            else",
    "              Log('NshDeleteUpdaterBackups: failed ' + Name);",
    "          end;",
    "        end;",
    "      until not FindNext(FindRec);",
    "    finally",
    "      FindClose(FindRec);",
    "    end;",
    "  end;",
    "end;",
    ""
  ) -join $nl
  $funcMarker = "procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);"
  $funcIndex = $script.IndexOf($funcMarker)
  if ($funcIndex -ge 0) {
    $script = $script.Insert($funcIndex, $helper + $nl)
    $exitBlock = "if CurUninstallStep <> usUninstall then${nl}    Exit;"
    if ($script.Contains($exitBlock)) {
      $script = $script.Replace($exitBlock, $exitBlock + "${nl}  NshDeleteUpdaterBackups;")
    }
    $patched = $true
  } else {
    Write-Warning "package-windows: no CurUninstallStepChanged in $($iss.Name); skipped Pascal updater-backup cleanup patch"
  }
}
if ($patched) {
  [System.IO.File]::WriteAllText($iss.FullName, $script, [System.Text.UTF8Encoding]::new($false))
  Write-Host "package-windows: patched $($iss.Name) to remove stale updater backups on install/uninstall"
  $isccExe = $null
  if (Test-Path $iscc) {
    $isccExe = $iscc
  } else {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $isccExe = $cmd.Source }
  }
  if ($isccExe) {
    # The generated .iss has no OutputDir; ISCC defaults to `<script dir>\Output\`.
    # Pass /O explicitly so the patched script overwrites the installer that
    # nsh package built in the output directory (derived from OutputBaseFilename).
    $setupName = "AudioLink-setup.exe"
    if ($script -match '(?m)^OutputBaseFilename=(.+?)\s*$') {
      $setupName = "$($Matches[1].Trim()).exe"
    }
    $setupPath = Join-Path $resolvedOut $setupName
    & $isccExe /Q "/O$resolvedOut" $iss.FullName
    if ($LASTEXITCODE -ne 0) {
      throw "ISCC failed to recompile patched installer script (exit $LASTEXITCODE): $($iss.FullName)"
    }
    Write-Host "package-windows: recompiled patched installer $setupPath"
  } else {
    Write-Warning "package-windows: ISCC.exe unavailable; patched .iss written but setup.exe was not rebuilt"
  }
}
exit 0
