<#
.SYNOPSIS
  Builds the Windows installer (docs/api/installer.md): the app, `rigg.exe` and `rigg-shim.exe`.

.DESCRIPTION
  The result is target\release\bundle\nsis\rigg_<version>_x64-setup.exe. Nothing is installed.
  Tauri downloads NSIS, the program that makes installers, the first time.
#>
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
  cargo build --release --locked -p rigg-cli -p rigg-shim
  # Tauri looks for each extra program under its name plus the target it was built for.
  $target = (rustc -vV | Select-String '^host: (.+)$').Matches[0].Groups[1].Value
  $binaries = Join-Path $root 'app\src-tauri\binaries'
  New-Item -ItemType Directory -Force $binaries | Out-Null
  foreach ($name in 'rigg', 'rigg-shim') {
    Copy-Item "target\release\$name.exe" (Join-Path $binaries "$name-$target.exe") -Force
  }
  # Not `npm --prefix`: it leaks npm_config_prefix into the build.
  Push-Location app
  $configs = @('--config', 'src-tauri/tauri.bundle.conf.json')
  # With the signing key (releases only) the installer also gets its .sig for updates.
  if ($env:TAURI_SIGNING_PRIVATE_KEY) { $configs += '--config', 'src-tauri/tauri.updater.conf.json' }
  try { npx tauri build @configs } finally { Pop-Location }
  Get-ChildItem target\release\bundle\nsis\*-setup.exe | Select-Object FullName, Length
} finally { Pop-Location }
