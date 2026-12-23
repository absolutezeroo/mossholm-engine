# PowerShell variant of protect-files.sh (same logic). Not enabled: settings.json runs the bash one.
# Semantics: exit 0 = no objection; exit 2 = blocked, stderr is shown to Claude.
$ErrorActionPreference = 'Stop'
try { $data = [Console]::In.ReadToEnd() | ConvertFrom-Json } catch { exit 0 }
$file = $data.tool_input.file_path
if ([string]::IsNullOrEmpty($file)) { exit 0 }

function Normalize([string]$p) { return (($p -replace '\\', '/') -replace '/+', '/') }
$path = Normalize $file
# The file's path in the working tree that holds it, which may be a worktree: git is asked from the
# nearest folder that exists. Outside any repository, $rel stays the whole path and $tree empty.
$dir = Split-Path -Parent $file
$rest = Split-Path -Leaf $file
while ($dir -and -not (Test-Path -LiteralPath $dir)) {
    $rest = "$(Split-Path -Leaf $dir)/$rest"
    $dir = Split-Path -Parent $dir
}
$rel = $path
$tree = ''
if ($dir) {
    $ErrorActionPreference = 'Continue'
    $top = & git -C $dir rev-parse --show-toplevel 2>$null
    if ($LASTEXITCODE -eq 0) {
        $tree = "$top"
        $rel = "$(& git -C $dir rev-parse --show-prefix 2>$null)$rest"
    }
    $ErrorActionPreference = 'Stop'
}
$allow = ",$($env:CLAUDE_ALLOW_PROTECTED),"

function Test-Allowed([string]$key) { return $allow.Contains(",$key,") }
function Block([string]$msg) {
    [Console]::Error.WriteLine("Protected file: $rel")
    [Console]::Error.WriteLine($msg)
    exit 2
}

$p = "/$rel"
if ($p -like '*/.env.example') { exit 0 }
if ($p -like '*/.env' -or $p -like '*/.env.*' -or $p -like '*/secrets/*') {
    Block "An agent neither reads nor writes secrets. Ask the user to make the change."
}
if ($p -like '*/Cargo.lock' -and -not (Test-Allowed 'lock')) {
    Block "Do not edit Cargo.lock by hand: use 'cargo add', 'cargo update -p <crate>', or let cargo regenerate it."
}
if ($p -like '*/.github/workflows/*' -and -not (Test-Allowed 'workflows')) {
    Block "The CI workflows change only on the user's explicit request (CLAUDE_ALLOW_PROTECTED=workflows)."
}
if (($p -like '*/.claude/settings.json' -or $p -like '*/.claude/hooks/*') -and -not (Test-Allowed 'agent-config')) {
    Block "The hooks' and permissions' configuration is the human's (CLAUDE_ALLOW_PROTECTED=agent-config)."
}
if ($p -like '*/.claude/skills/*') {
    Block "'.claude/skills' is a generated copy: edit '.agents/skills/', then run 'cargo xtask sync-skills'."
}
if ($p -like '*/migrations/*.sql' -and -not (Test-Allowed 'migrations')) {
    $committed = $false
    if ($tree) {
        $ErrorActionPreference = 'Continue'
        & git -C $tree cat-file -e "HEAD:$rel" 2>$null
        $committed = $LASTEXITCODE -eq 0
        $ErrorActionPreference = 'Stop'
    }
    if ($committed) {
        Block "This migration is already committed (so perhaps applied). Create a new one with 'sqlx migrate add -r <name>'."
    }
    if (-not $tree -and (Test-Path -LiteralPath $file)) {
        Block "Cannot tell whether this migration is committed; create a new migration instead."
    }
}
exit 0
