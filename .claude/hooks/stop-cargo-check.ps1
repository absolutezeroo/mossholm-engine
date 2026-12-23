# PowerShell variant of stop-cargo-check.sh.
# exit 2 = stop blocked, stderr shown to Claude. Skip it once: $env:CLAUDE_SKIP_STOP_CHECK = "1"
$ErrorActionPreference = 'Continue'
if ($env:CLAUDE_SKIP_STOP_CHECK -eq '1') { exit 0 }
$project = if ($env:CLAUDE_PROJECT_DIR) { $env:CLAUDE_PROJECT_DIR } else { (Get-Location).Path }
# The working tree the session is in: a worktree of this repository when it works in one.
function Common([string]$dir) {
    if ([string]::IsNullOrEmpty($dir) -or -not (Test-Path -LiteralPath $dir)) { return '' }
    $common = & git -C $dir rev-parse --path-format=absolute --git-common-dir 2>$null
    if ($LASTEXITCODE -eq 0) { return "$common" } else { return '' }
}
$root = $project
try { $cwd = ([Console]::In.ReadToEnd() | ConvertFrom-Json).cwd } catch { $cwd = '' }
if ((Common $cwd) -ne '' -and (Common $cwd) -eq (Common $project)) {
    $root = & git -C $cwd rev-parse --show-toplevel
}
Set-Location -LiteralPath $root
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { exit 0 }
if (-not (Test-Path Cargo.toml)) { exit 0 }

& git rev-parse --is-inside-work-tree *> $null
if ($LASTEXITCODE -eq 0) {
    $changed = & git status --porcelain --untracked-files=all -- '*.rs' '*.toml' 'Cargo.lock' 2>$null
    if ([string]::IsNullOrWhiteSpace(($changed | Out-String))) { exit 0 }
}

$out = & cargo check --workspace --all-targets --quiet --message-format=short 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) {
    [Console]::Error.WriteLine("The Stop hook ran 'cargo check --workspace --all-targets' in ${root}: it does not compile.")
    [Console]::Error.WriteLine("Fix these errors before finishing (first 60 lines):")
    [Console]::Error.WriteLine((($out -split "`n") | Select-Object -First 60) -join "`n")
    exit 2
}
exit 0
