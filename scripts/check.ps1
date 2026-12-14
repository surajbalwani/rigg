<#
.SYNOPSIS
  Runs every check that must pass before a commit (the same steps as .github/workflows/ci.yml).

.DESCRIPTION
  Each step's full output goes to target\check-logs\<step>.log, and a summary table is
  printed at the end (and saved to target\check-logs\summary.txt), so a resumed session can
  see exactly what failed without re-running everything.

  Steps keep going after a failure, so one run shows the whole picture.

.PARAMETER Quick
  Skip the slow steps (both coverage runs, the desktop app build and cargo deny).

.PARAMETER Only
  Run only the named steps, e.g. -Only fmt,clippy.

.PARAMETER Repeat
  Run the UI test suite this many times in a row (default 1). Use 3+ when accepting
  new tests: a test that passes once can still be flaky (timing races).

.PARAMETER ListSteps
  Print the steps (name, command, directory and extra environment) as JSON and exit without
  running anything.
  scripts/check.test.mjs uses it.

.EXAMPLE
  pwsh scripts/check.ps1
  pwsh scripts/check.ps1 -Quick
  pwsh scripts/check.ps1 -Only ui-test,ui-build
  pwsh scripts/check.ps1 -Only ui-test -Repeat 5
  pwsh scripts/check.ps1 -ListSteps
#>
[CmdletBinding()]
param(
  [switch]$Quick,
  [string[]]$Only,
  [ValidateRange(1, 50)][int]$Repeat = 1,
  [switch]$ListSteps
)

$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
$logDir = Join-Path $root 'target\check-logs'
New-Item -ItemType Directory -Force $logDir | Out-Null

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (-not (Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path $cargoBin)) {
  $env:PATH = "$cargoBin;$env:PATH"
}

# Order matters: the Tauri crate embeds app\dist, so the UI builds before the app.
$steps = @(
  @{ Name = 'guard-test';  Dir = '.';   Cmd = 'node --test scripts/*.test.mjs' }
  @{ Name = 'ui-lint';     Dir = 'app'; Cmd = 'npm run lint' }
  @{ Name = 'ui-format';   Dir = 'app'; Cmd = 'npm run format:check' }
  @{ Name = 'ui-build';    Dir = 'app'; Cmd = 'npm run build' }
  @{ Name = 'ui-test';     Dir = 'app'; Cmd = ((1..$Repeat | ForEach-Object { 'npm test' }) -join ' && ') }
  @{ Name = 'ui-coverage'; Dir = 'app'; Cmd = 'npm run test:coverage'; Slow = $true }
  @{ Name = 'fmt';         Dir = '.';   Cmd = 'cargo fmt --all --check' }
  @{ Name = 'clippy';      Dir = '.';   Cmd = 'cargo clippy --workspace --all-targets --locked -- -D warnings' }
  @{ Name = 'doc';         Dir = '.';   Cmd = 'cargo doc -p rigg-core --no-deps --locked'; Env = @{ RUSTDOCFLAGS = '-D warnings' } }
  @{ Name = 'rust-test';   Dir = '.';   Cmd = 'cargo test --workspace --exclude rigg-app --locked' }
  @{ Name = 'app-build';   Dir = '.';   Cmd = 'cargo build -p rigg-app --locked'; Slow = $true }
  # `clean` first: stale instrumented binaries in target\llvm-cov-target are otherwise merged into
  # the report as never-run code (it faked a coverage drop in M2.6).
  @{ Name = 'rust-cov';    Dir = '.';   Cmd = 'cargo llvm-cov clean --workspace && cargo llvm-cov --workspace --exclude rigg-app --exclude rigg-bench --locked --summary-only --fail-under-lines 90'; Slow = $true }
  # Advisories, licenses, bans and sources (deny.toml); Slow because it fetches the advisory database.
  @{ Name = 'deny';        Dir = '.';   Cmd = 'cargo deny check'; Slow = $true }
  # Spelling; needs `cargo install typos-cli --locked`. Configured in _typos.toml.
  @{ Name = 'typos';       Dir = '.';   Cmd = 'typos' }
)

if ($ListSteps) {
  ConvertTo-Json -Compress -InputObject @($steps | ForEach-Object {
    $env = [ordered]@{}
    if ($_.Env) { foreach ($k in $_.Env.Keys) { $env[$k] = $_.Env[$k] } }
    [ordered]@{ name = $_.Name; cmd = $_.Cmd; dir = $_.Dir; env = $env }
  })
  exit 0
}

$results = foreach ($s in $steps) {
  if ($Only -and $s.Name -notin $Only) { continue }
  if ($Quick -and $s.Slow) {
    [pscustomobject]@{ Step = $s.Name; Result = 'skipped'; Seconds = 0; Log = '' }
    continue
  }
  $log = Join-Path $logDir "$($s.Name).log"
  Write-Host "==> $($s.Name): $($s.Cmd)" -ForegroundColor Cyan
  $sw = [Diagnostics.Stopwatch]::StartNew()
  Push-Location (Join-Path $root $s.Dir)
  $saved = @{}
  if ($s.Env) { foreach ($k in $s.Env.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); Set-Item "Env:$k" $s.Env[$k] } }
  try {
    & cmd.exe /d /c "($($s.Cmd)) > `"$log`" 2>&1"
    $code = $LASTEXITCODE
  } finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
    Pop-Location
  }
  $sw.Stop()
  $result = if ($code -eq 0) { 'pass' } else { "FAIL ($code)" }
  $color = if ($code -eq 0) { 'Green' } else { 'Red' }
  Write-Host "    $result in $([int]$sw.Elapsed.TotalSeconds)s" -ForegroundColor $color
  if ($code -ne 0) { Get-Content $log -Tail 15 | ForEach-Object { Write-Host "    | $_" } }
  [pscustomobject]@{ Step = $s.Name; Result = $result; Seconds = [int]$sw.Elapsed.TotalSeconds; Log = $log }
}

$stamp = Get-Date -Format 'yyyy-MM-dd HH:mm'
$table = $results | Format-Table -AutoSize | Out-String
$summary = "check.ps1 run at $stamp`n$table"
Set-Content -Path (Join-Path $logDir 'summary.txt') -Value $summary
Write-Host $summary

if ($results | Where-Object { $_.Result -like 'FAIL*' }) { exit 1 }
exit 0
