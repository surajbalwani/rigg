<#
.SYNOPSIS
  Tries rigg for real on a clean Windows machine: the installer (docs/api/installer.md), or
  moving another Node.js manager into rigg (docs/api/move.md).

.DESCRIPTION
  This installs and uninstalls programs and changes PATH and the registry. It only runs on the
  machines GitHub throws away after each job (.github/workflows/clean-windows.yml).
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory)]
  [ValidateSet('installer', 'node', 'node-fresh', 'nvm1', 'nvm2', 'nvm2-root', 'nvm2-link', 'volta', 'fnm', 'scoop', 'choco')]
  [string]$Case
)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'This changes the PC it runs on, so it only runs on a GitHub-hosted machine.'
}

$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $env:RUNNER_TEMP 'rigg-clean'
New-Item -ItemType Directory -Force $work | Out-Null
$data = Join-Path $env:LOCALAPPDATA 'rigg'
$app = Join-Path $env:LOCALAPPDATA 'Programs\rigg'
$bin = Join-Path $data 'bin'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'rigg.lnk'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\rigg'
$newer = '22.24.0'
$older = '20.20.2'
$script:failed = @()

# ------------------------------------------------------------------------------- helpers

function Check([string]$What, [bool]$Ok, $Detail = '') {
  if ($Ok) { Write-Host "  ok    $What" }
  else {
    Write-Host "  FAIL  $What  $Detail"
    $script:failed += $What
  }
}

function Title([string]$Text) { Write-Host "`n== $Text" }

# The user PATH exactly as stored: text and kind.
function Get-UserPath {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
  try {
    [pscustomobject]@{
      Text = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
      Kind = if ($null -ne $key.GetValue('Path')) { [string]$key.GetValueKind('Path') } else { 'none' }
    }
  } finally { $key.Close() }
}

function Test-OnPath { (Get-UserPath).Text.Split(';') -contains $bin }

function Expand-With([hashtable]$Vars, [string]$Text) {
  [regex]::Replace($Text, '%([^%]+)%', { param($m) $v = $Vars[$m.Groups[1].Value]; if ($v) { $v } else { $m.Value } })
}

# A folder, two levels deep, with where its links go.
function Show-Folder([string]$Dir) {
  Write-Host "  $Dir$(if (-not (Test-Path $Dir)) { ' (not there)' })"
  Get-ChildItem $Dir -Force -Recurse -Depth 2 -ErrorAction SilentlyContinue | Select-Object -First 70 | ForEach-Object {
    Write-Host "    $($_.FullName.Substring($Dir.Length)) $(if ($_.LinkType) { "[$($_.LinkType) $($_.Target)]" })"
  }
}

# What a terminal opened now would get: the variables stored in the registry, and the few that
# Windows adds. Nothing this job inherited leaks in.
function Get-NewTerminalVariables {
  $vars = @{}
  foreach ($name in 'SystemRoot', 'SystemDrive', 'USERPROFILE', 'USERNAME', 'USERDOMAIN', 'COMPUTERNAME',
    'HOMEDRIVE', 'HOMEPATH', 'APPDATA', 'LOCALAPPDATA', 'ProgramData', 'ProgramFiles', 'ProgramFiles(x86)',
    'ProgramW6432', 'CommonProgramFiles', 'PUBLIC', 'ALLUSERSPROFILE') {
    $value = [Environment]::GetEnvironmentVariable($name)
    if ($value) { $vars[$name] = $value }
  }
  # Like Windows: plain values first, then the ones with %variables%, and PATH from both.
  $path = @()
  $keys = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('SYSTEM\CurrentControlSet\Control\Session Manager\Environment'),
  [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
  foreach ($kind in 'String', 'ExpandString') {
    foreach ($key in $keys) {
      foreach ($name in $key.GetValueNames()) {
        if ($name -eq 'Path' -or $key.GetValueKind($name) -ne $kind) { continue }
        $vars[$name] = Expand-With $vars $key.GetValue($name, '', 'DoNotExpandEnvironmentNames')
      }
    }
  }
  foreach ($key in $keys) { $path += Expand-With $vars $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
  $vars['Path'] = ($path | Where-Object { $_ }) -join ';'
  $vars
}

# Runs a program and gives its exit code. Unlike Start-Process -Wait, it does not wait for
# programs that one started.
function Invoke-Program([string]$File, [string]$Arguments, [int]$Seconds = 300, [hashtable]$Extra = @{}, [switch]$Capture) {
  $info = [Diagnostics.ProcessStartInfo]::new($File, $Arguments)
  $info.UseShellExecute = $false
  $info.WorkingDirectory = $work
  $info.RedirectStandardOutput = [bool]$Capture
  $info.Environment.Clear()
  $vars = Get-NewTerminalVariables
  foreach ($k in $Extra.Keys) { $vars[$k] = $Extra[$k] }
  foreach ($k in $vars.Keys) { $info.Environment[$k] = [string]$vars[$k] }
  $p = [Diagnostics.Process]::Start($info)
  $out = if ($Capture) { $p.StandardOutput.ReadToEndAsync() }
  if (-not $p.WaitForExit($Seconds * 1000)) {
    Write-Host "  still running after $Seconds s: $File $Arguments"
    $p.Kill($true)
    return [pscustomobject]@{ Code = -999; Out = '' }
  }
  [pscustomobject]@{ Code = $p.ExitCode; Out = if ($Capture) { $out.Result.Trim() } else { '' } }
}

# A command line in a terminal opened now.
function Invoke-NewTerminal([string]$Command, [int]$Seconds = 300) {
  $r = Invoke-Program "$env:SystemRoot\System32\cmd.exe" "/d /s /c `"$Command 2>&1`"" $Seconds -Capture
  Write-Host "  > $Command  [$($r.Code)]"
  if ($r.Out) { $r.Out -split "`r?`n" | Select-Object -Last 15 | ForEach-Object { Write-Host "    $_" } }
  $r
}

function Get-Download([string]$Url, [string]$Name) {
  $file = Join-Path $work $Name
  Invoke-WebRequest $Url -OutFile $file -MaximumRetryCount 3 -RetryIntervalSec 5
  $file
}

function Get-Product([string]$Name) {
  Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
    Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -like $Name }
}

# GitHub's machine comes with Node.js and its own npm settings. A new PC has neither.
function Remove-PreinstalledNode {
  foreach ($p in Get-Product 'Node.js*') {
    $r = Invoke-Program "$env:SystemRoot\System32\msiexec.exe" "/x $($p.PSChildName) /qn /norestart"
    Write-Host "  removed the preinstalled $($p.DisplayName) [$($r.Code)]"
  }
  foreach ($scope in 'Machine', 'User') {
    foreach ($name in @([Environment]::GetEnvironmentVariables($scope).Keys)) {
      if ($name -like 'npm_config_*') { [Environment]::SetEnvironmentVariable($name, $null, $scope) }
    }
  }
  $r = Invoke-NewTerminal 'where node'
  Check 'the machine starts without Node.js' ($r.Code -ne 0) $r.Out
}

function Exit-WithResult {
  if ($script:failed) {
    Write-Host "`n$($script:failed.Count) failed:"
    $script:failed | ForEach-Object { Write-Host "  - $_" }
    exit 1
  }
  Write-Host "`nEverything worked."
  exit 0
}

# ----------------------------------------------------------------------------- installer

Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Windows {
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr w, Each e, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static string Text(IntPtr h) { var s = new StringBuilder(2000); GetWindowText(h, s, 2000); return s.ToString(); }
  public static IntPtr Find(string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { if (IsWindowVisible(h) && Text(h) == title) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static List<IntPtr> Children(IntPtr w) {
    var list = new List<IntPtr>();
    EnumChildWindows(w, (h, l) => { if (IsWindowVisible(h)) list.Add(h); return true; }, IntPtr.Zero);
    return list;
  }
  public static void Click(IntPtr h) { PostMessage(h, 0xF5, IntPtr.Zero, IntPtr.Zero); }
}
'@

# Waits for a control with this text in the window, and clicks it.
function Push-Control([string]$Window, [string]$Text, [int]$Seconds = 60) {
  $end = (Get-Date).AddSeconds($Seconds)
  do {
    $w = [Windows]::Find($Window)
    if ($w -ne [IntPtr]::Zero) {
      foreach ($c in [Windows]::Children($w)) {
        if ([Windows]::Text($c).Replace('&', '') -eq $Text) {
          [Windows]::Click($c)
          Start-Sleep -Milliseconds 500
          return $true
        }
      }
    }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $end)
  Write-Host "  no '$Text' in '$Window'; it shows: $((Get-WindowText $Window) -join ' | ')"
  $false
}

function Get-WindowText([string]$Window) {
  $w = [Windows]::Find($Window)
  if ($w -ne [IntPtr]::Zero) { [Windows]::Children($w) | ForEach-Object { [Windows]::Text($_) } | Where-Object { $_.Trim() } }
}

function Wait-Until([scriptblock]$Condition, [int]$Seconds = 60) {
  $end = (Get-Date).AddSeconds($Seconds)
  while (-not (& $Condition)) {
    if ((Get-Date) -gt $end) { return $false }
    Start-Sleep -Milliseconds 300
  }
  $true
}

# The uninstaller copies itself to the temp folder and carries on from there, so waiting for the
# first program is not enough.
function Invoke-Uninstall {
  $r = Invoke-Program "$app\uninstall.exe" '/S'
  Check 'uninstalling finishes' (Wait-Until { -not (Test-Path $uninstallKey) -and -not (Test-Path "$app\uninstall.exe") } 120) $r.Code
}

function Test-Installer {
  $setup = (Get-ChildItem "$root\target\release\bundle\nsis\*-setup.exe").FullName
  $version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
  Title "The machine ($setup, $version)"
  Remove-PreinstalledNode
  # A PATH someone may have: an entry with a variable, and the kind that keeps it working.
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
  $key.SetValue('Path', '%USERPROFILE%\my tools;C:\other\', 'ExpandString')
  $key.Close()
  $before = Get-UserPath
  $same = { $now = Get-UserPath; $now.Text -ceq $before.Text -and $now.Kind -eq $before.Kind }

  Title 'First install'
  $r = Invoke-Program $setup '/S'
  Check 'it says it worked' ($r.Code -eq 0) $r.Code
  foreach ($f in 'rigg-app.exe', 'rigg.exe', 'rigg-shim.exe', 'uninstall.exe') { Check "$f is in the app folder" (Test-Path "$app\$f") }
  foreach ($f in 'rigg.exe', 'rigg-shim.exe') { Check "$f is in the folder on PATH" (Test-Path "$bin\$f") }
  $now = Get-UserPath
  Check 'rigg is first on PATH and the rest is untouched' ($now.Text -ceq "$bin;$($before.Text)") $now.Text
  Check 'PATH keeps its kind' ($now.Kind -eq 'ExpandString') $now.Kind
  Check 'it is in the Start menu' (Test-Path $shortcut)
  Check 'Windows lists it with its version' ((Get-ItemProperty $uninstallKey).DisplayVersion -eq $version)
  Check 'there is no node before rigg has one' (-not (Test-Path "$bin\node.exe"))
  $r = Invoke-NewTerminal 'rigg --version'
  Check 'rigg works in a new terminal' ($r.Out -eq "rigg $version") $r.Out

  Title 'Node.js and a global tool'
  $r = Invoke-NewTerminal "rigg install $newer"
  Check 'rigg installs Node.js' ($r.Code -eq 0)
  $r = Invoke-NewTerminal "rigg default $newer"
  $r = Invoke-NewTerminal 'node --version'
  Check 'node runs in a new terminal' ($r.Out -eq "v$newer") $r.Out
  $r = Invoke-NewTerminal 'npm install -g cowsay'
  $r = Invoke-NewTerminal 'cowsay hello'
  Check 'a global tool runs in a new terminal' ($r.Code -eq 0 -and $r.Out -match 'hello')

  Title 'The app'
  $open = Start-Process "$app\rigg-app.exe" -PassThru
  Start-Sleep 8
  Check 'the app opens and stays open' (-not $open.HasExited)

  Title 'Installing again while the app and a Node.js program are open'
  $busy = Start-Process "$bin\node.exe" '-e "setInterval(()=>{},1000)"' -PassThru -WindowStyle Hidden
  Start-Sleep 2
  $r = Invoke-Program $setup '/S'
  Check 'it says it worked' ($r.Code -eq 0) $r.Code
  Check 'the program that was running still runs' (-not $busy.HasExited)
  Check 'PATH has rigg once' ((Get-UserPath).Text -ceq "$bin;$($before.Text)") (Get-UserPath).Text
  $r = Invoke-NewTerminal 'node --version'
  Check 'the version is still there' ($r.Out -eq "v$newer") $r.Out
  Get-Process node, rigg-app -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$env:LOCALAPPDATA\*" } | Stop-Process -Force

  Title 'PATH stays off when it was taken off'
  $r = Invoke-Program "$app\rigg.exe" 'installer prepare --path remove'
  $r = Invoke-Program $setup '/S'
  Check 'installing again leaves it off' (& $same) (Get-UserPath).Text
  $r = Invoke-Program "$app\rigg.exe" 'installer prepare --path add'

  Title 'An update'
  Remove-Item $shortcut
  Set-ItemProperty $uninstallKey DisplayVersion '0.0.1'
  $r = Invoke-Program $setup '/P /UPDATE'
  Check 'it says it worked' ($r.Code -eq 0) $r.Code
  Check 'the version is the new one' ((Get-ItemProperty $uninstallKey).DisplayVersion -eq $version)
  Check 'a shortcut someone deleted stays deleted' (-not (Test-Path $shortcut))
  Check 'PATH stays as it was' (Test-OnPath)
  $r = Invoke-Program "$app\uninstall.exe" "/S /UPDATE _?=$app"
  Check 'the uninstaller of an update keeps PATH and the versions' ((Test-OnPath) -and (Test-Path "$data\versions\node\$newer\node.exe"))
  $r = Invoke-Program $setup '/S /UPDATE'

  Title 'An older version'
  Set-ItemProperty $uninstallKey DisplayVersion '99.0.0'
  $r = Invoke-Program $setup '/S'
  Check 'it is refused' ($r.Code -eq 1) $r.Code
  Check 'nothing changed' ((Get-ItemProperty $uninstallKey).DisplayVersion -eq '99.0.0')
  Set-ItemProperty $uninstallKey DisplayVersion $version

  Title 'The folder of the versions'
  $r = Invoke-Program $setup "/S /D=$data\app"
  Check 'it is refused' ($r.Code -eq 2) $r.Code
  Check 'nothing was put there' (-not (Test-Path "$data\app\rigg.exe"))

  Title 'Uninstalling while a program is in use'
  'mine' | Set-Content "$data\notes.txt"
  $busy = Start-Process "$data\versions\node\$newer\node.exe" '-e "setInterval(()=>{},1000)"' -PassThru -WindowStyle Hidden
  Start-Sleep 2
  $r = Invoke-Program "$app\uninstall.exe" "/S _?=$app"
  Check 'it says that something was left' ($r.Code -eq 3) $r.Code
  Check 'PATH is exactly as before rigg' (& $same) (Get-UserPath).Text
  Check 'the program in use is still there' (Test-Path "$data\versions\node\$newer\node.exe")
  Check 'the app is gone' (-not (Test-Path "$app\rigg-app.exe") -and -not (Test-Path "$app\rigg.exe"))
  Check 'Windows no longer lists it' (-not (Test-Path $uninstallKey))
  Check 'a file of your own stays' (Test-Path "$data\notes.txt")
  Stop-Process $busy -Force
  Remove-Item -Recurse -Force $app, $data

  Title 'The pages, with PATH unticked'
  $p = Start-Process $setup -PassThru
  $ok = Push-Control 'rigg Setup' 'Add rigg to PATH'
  $ok = $ok -and (Push-Control 'rigg Setup' 'Install')
  Check 'the install page works' $ok
  $ok = Push-Control 'rigg Setup' 'Open rigg now' 180
  $text = Get-WindowText 'rigg Setup'
  Check 'the last page shows' ($ok -and $text -contains 'rigg is installed') ($text -join ' | ')
  Check 'it says nothing about terminals without PATH' (-not ($text -match 'terminal'))
  Check 'Finish closes it' ((Push-Control 'rigg Setup' 'Finish') -and $p.WaitForExit(30000))
  Check 'PATH is untouched' (& $same) (Get-UserPath).Text
  Check 'the app does not open when that was unticked' (-not (Get-Process rigg-app -ErrorAction SilentlyContinue))

  Title 'The pages again, over that install'
  $p = Start-Process $setup -PassThru
  $ok = Push-Control 'rigg Setup' 'Install'
  $ok = (Push-Control 'rigg Setup' 'Finish' 180) -and $p.WaitForExit(30000)
  Check 'it finishes' $ok
  Check 'the box showed PATH as it was: off' (& $same) (Get-UserPath).Text
  Check 'the app opens' (Wait-Until { Get-Process rigg-app -ErrorAction SilentlyContinue } 20)
  Get-Process rigg-app -ErrorAction SilentlyContinue | Stop-Process -Force

  Title 'The uninstall page'
  $r = Invoke-Program "$app\rigg.exe" 'installer prepare --path add'
  $r = Invoke-NewTerminal "rigg install $newer"
  $p = Start-Process "$app\uninstall.exe" -PassThru
  $null = Wait-Until { [Windows]::Find('rigg Uninstall') -ne [IntPtr]::Zero }
  Start-Sleep 2
  $text = (Get-WindowText 'rigg Uninstall') -join "`n"
  Check 'it says what goes' ($text -match "Node $([regex]::Escape($newer))" -and $text -match 'PATH' -and $text -match "won't have Node.js") $text
  Check 'Uninstall works' (Push-Control 'rigg Uninstall' 'Uninstall')
  Check 'it finishes' (Wait-Until { -not (Test-Path $uninstallKey) -and -not (Test-Path $app) } 120)
  Check 'PATH is exactly as before rigg' (& $same) (Get-UserPath).Text
  Check 'its data is gone' (-not (Test-Path $data))
  Check 'the Start menu entry is gone' (-not (Test-Path $shortcut))
  Check 'the window data is gone' (Wait-Until { -not (Test-Path "$env:LOCALAPPDATA\dev.rigg.app") } 10)
  Check 'the registry is clean' (-not (Get-ChildItem HKCU:\Software | Where-Object { Test-Path "$($_.PSPath)\rigg" }))

  Title 'Without PATH, silently'
  $r = Invoke-Program $setup '/S /NOPATH'
  Check 'it says it worked' ($r.Code -eq 0) $r.Code
  Check 'PATH is untouched' (& $same) (Get-UserPath).Text
  Invoke-Uninstall
  Check 'nothing is left' (-not (Test-Path $data) -and -not (Test-Path $app))

  Title 'Another folder, picked with Browse'
  $place = Join-Path $work 'my programs'
  New-Item -ItemType Directory -Force $place | Out-Null
  $p = Start-Process $setup "/D=$place" -PassThru
  $ok = Push-Control 'rigg Setup' 'Browse...'
  $ok = $ok -and (Push-Control 'Browse For Folder' 'OK')
  Check 'a folder can be picked' ($ok -and (Wait-Until { [Windows]::Find('Browse For Folder') -eq [IntPtr]::Zero } 20))
  $ok = (Push-Control 'rigg Setup' 'Install') -and (Push-Control 'rigg Setup' 'Open rigg now' 180)
  Check 'it installs' ($ok -and (Push-Control 'rigg Setup' 'Finish') -and $p.WaitForExit(30000))
  Check 'the app is in a folder of its own there' (Test-Path "$place\rigg\rigg-app.exe")
  Check 'and nowhere else' (-not (Test-Path $app) -and -not (Test-Path "$place\rigg-app.exe"))
  Check 'rigg works in a new terminal' ((Invoke-NewTerminal 'rigg --version').Out -eq "rigg $version")
  $app = "$place\rigg"
  Invoke-Uninstall
  Check 'PATH is exactly as before rigg' (& $same) (Get-UserPath).Text
  Check 'the folder that was picked stays' (Wait-Until { (Test-Path $place) -and -not (Test-Path $app) } 20)
}

# ---------------------------------------------------------------------------------- move

function Install-Tool([string]$Command) {
  $r = Invoke-NewTerminal $Command 600
  if ($r.Code -ne 0) { throw "could not prepare the machine: $Command" }
}

function Install-Msi([string]$File) {
  $r = Invoke-Program "$env:SystemRoot\System32\msiexec.exe" "/i `"$File`" /qn /norestart"
  if ($r.Code -ne 0) { throw "msiexec failed with $($r.Code): $File" }
}

# Puts one manager on the machine the way its users do, with Node.js and the tool cowsay.
# Gives the versions it has, and a check that it is gone.
function Install-Manager {
  switch -Regex ($Case) {
    '^node' {
      Install-Msi (Get-Download "https://nodejs.org/dist/v$newer/node-v$newer-x64.msi" 'node.msi')
      Install-Tool 'npm install -g cowsay'
      return @{ Versions = @($newer); Gone = { -not (Get-Product 'Node.js*') -and -not (Test-Path "$env:ProgramFiles\nodejs") } }
    }
    '^nvm' {
      $url = if ($Case -eq 'nvm1') { '1.2.2/nvm-setup.exe' } else { 'v2.1.0/nvm-2.1.0-x64-setup.exe' }
      $exe = Get-Download "https://github.com/coreybutler/nvm-windows/releases/download/$url" 'nvm-setup.exe'
      $r = Invoke-Program $exe '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'
      Write-Host "  nvm's installer [$($r.Code)]"
      Get-Product '*nvm*' | Format-List DisplayName, DisplayVersion, UninstallString, InstallLocation, PSPath | Out-String | Write-Host
      $vars = Get-NewTerminalVariables
      Write-Host "  NVM_HOME=$($vars['NVM_HOME']) NVM_SYMLINK=$($vars['NVM_SYMLINK'])"
      $script:nvmVersions = $vars['NVM_HOME']
      if ($Case -eq 'nvm2-root') {
        $script:nvmVersions = "$env:SystemDrive\dev tools\nvm\installs"
        New-Item -ItemType Directory -Force $script:nvmVersions | Out-Null
        Install-Tool "nvm cfg set `"root=$script:nvmVersions`""
      }
      if ($Case -eq 'nvm2-link') { Install-Tool 'nvm cfg set mode=link' }
      Install-Tool "nvm install $older"
      Install-Tool "nvm install $newer"
      Install-Tool "nvm use $newer"
      Install-Tool 'npm install -g cowsay'
      $script:nvmFolder = $vars['NVM_HOME']
      Show-Folder $script:nvmFolder
      if ($Case -eq 'nvm2-root') {
        Show-Folder $script:nvmVersions
        if (-not (Test-Path "$script:nvmVersions\v$newer\node.exe")) { throw 'nvm did not use the other folder' }
      }
      reg query 'HKCU\Software\Author Software' /s 2>$null | ForEach-Object { Write-Host "    $_" }
      foreach ($v in $older, $newer) { Get-ChildItem $script:nvmFolder -Recurse -Depth 4 -Filter cowsay -Directory | ForEach-Object { Write-Host "    tool: $($_.FullName)" } }
      return @{ Versions = @($older, $newer); Gone = { -not (Get-Product '*NVM for Windows*') -and -not (Test-Path $script:nvmFolder) -and -not (Get-ChildItem $script:nvmVersions -Recurse -Filter node.exe -ErrorAction SilentlyContinue) } }
    }
    '^choco$' {
      Install-Tool "choco install nodejs --version=$newer --yes --no-progress"
      Install-Tool 'npm install -g cowsay'
      $null = Invoke-NewTerminal 'choco list'
      return @{ Versions = @($newer); Gone = { $null = Invoke-NewTerminal 'choco list'; -not (Get-Product 'Node.js*') -and -not (Test-Path "$env:ProgramFiles\nodejs") } }
    }
    '^volta$' {
      Install-Msi (Get-Download 'https://github.com/volta-cli/volta/releases/download/v2.0.2/volta-2.0.2-windows-x86_64.msi' 'volta.msi')
      Install-Tool "volta install node@$older"
      Install-Tool "volta install node@$newer"
      Install-Tool 'volta install cowsay'
      return @{ Versions = @($older, $newer); Gone = { -not (Get-Product 'Volta*') -and -not (Test-Path "$env:LOCALAPPDATA\Volta") } }
    }
    '^fnm$' {
      if (-not (Get-Command winget -ErrorAction SilentlyContinue)) { throw 'winget is not on this machine' }
      Install-Tool 'winget install --id Schniz.fnm --exact --silent --accept-source-agreements --accept-package-agreements --disable-interactivity'
      Install-Tool "fnm install $older"
      Install-Tool "fnm install $newer"
      Install-Tool "fnm default $newer"
      Install-Tool "fnm exec --using=$newer cmd /c npm install -g cowsay"
      return @{ Versions = @($older, $newer); Gone = { -not (Get-Product '*fnm*') -and -not (Test-Path "$env:APPDATA\fnm") -and (Invoke-NewTerminal 'where fnm').Code -ne 0 } }
    }
    '^scoop$' {
      $file = Get-Download 'https://get.scoop.sh' 'scoop.ps1'
      $pwsh = (Get-Process -Id $PID).Path
      $r = Invoke-Program $pwsh "-NoProfile -ExecutionPolicy Bypass -File `"$file`" -RunAsAdmin" 300
      if ($r.Code -ne 0) { throw "scoop's installer failed with $($r.Code)" }
      Install-Tool 'scoop install nodejs'
      Install-Tool 'npm install -g cowsay'
      $v = (Invoke-NewTerminal 'node --version').Out.TrimStart('v')
      return @{ Versions = @($v); Gone = { -not (Test-Path "$env:USERPROFILE\scoop\apps\nodejs") -and (Test-Path "$env:USERPROFILE\scoop\apps\scoop") } }
    }
  }
}

function Test-Move {
  # Where Cargo puts it depends on its version.
  $exe = Get-ChildItem "$root\target\debug" -Recurse -Filter 'clean_windows-*.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
  if (-not $exe) { throw 'The test program is not built.' }
  $mode = if ($Case -eq 'node-fresh') { 'fresh' } else { 'everything' }
  Title "The machine ($Case)"
  Remove-PreinstalledNode
  $manager = Install-Manager
  $active = (Invoke-NewTerminal 'node --version').Out
  $userPath = (Get-UserPath).Text
  Write-Host "  user PATH: $userPath"

  Title 'Moving into rigg'
  $r = Invoke-Program $exe.FullName '--ignored --nocapture --test-threads=1' 1200 @{
    GITHUB_ACTIONS     = $env:GITHUB_ACTIONS
    RUNNER_ENVIRONMENT = $env:RUNNER_ENVIRONMENT
    RUST_BACKTRACE     = '1'
    RIGG_TEST_MODE     = $mode
    RIGG_TEST_VERSIONS = $manager.Versions -join ','
    RIGG_TEST_SHIM     = "$root\target\debug\rigg-shim.exe"
  }
  Check 'the move works' ($r.Code -eq 0) $r.Code

  Title 'Afterwards'
  $gone = [bool](& $manager.Gone)
  Check 'the old one is gone' $gone
  if (-not $gone -and $script:nvmFolder) { Show-Folder $script:nvmFolder }
  Get-Product '*nvm*', '*fnm*', 'Volta*', 'Node.js*' -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "  still listed: $($_.DisplayName)" }
  $now = (Get-UserPath).Text
  Write-Host "  user PATH: $now"
  Check 'rigg is first on PATH' ($now.Split(';')[0] -eq $bin) $now
  $vars = Get-NewTerminalVariables
  foreach ($name in 'NVM_HOME', 'NVM_SYMLINK', 'VOLTA_HOME', 'FNM_DIR') { Check "$name is not set" (-not $vars[$name]) $vars[$name] }
  $r = Invoke-NewTerminal 'where node'
  Check "only rigg's node is left" ($r.Out -eq "$bin\node.exe") $r.Out
  $r = Invoke-NewTerminal 'node --version'
  Check 'node runs in a new terminal' ($r.Code -eq 0)
  if ($mode -eq 'everything') {
    if ($active -match '^v\d') { Check 'it is the version that was in use' ($r.Out -eq $active) "$($r.Out), was $active" }
    $r = Invoke-NewTerminal 'cowsay hello'
    Check 'the global tool runs in a new terminal' ($r.Code -eq 0 -and $r.Out -match 'hello')
    $r = Invoke-NewTerminal 'npm --version'
    Check 'npm runs' ($r.Code -eq 0)
  } else {
    $r = Invoke-NewTerminal 'cowsay hello'
    Check 'the old global tool is gone' ($r.Code -ne 0)
  }
}

if ($Case -eq 'installer') { Test-Installer } else { Test-Move }
Exit-WithResult
