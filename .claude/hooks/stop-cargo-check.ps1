# Variante PowerShell de stop-cargo-check.sh.
# exit 2 = arrêt bloqué, stderr renvoyé à Claude. Désactivation ponctuelle : $env:CLAUDE_SKIP_STOP_CHECK = "1"
$ErrorActionPreference = 'Continue'
if ($env:CLAUDE_SKIP_STOP_CHECK -eq '1') { exit 0 }
$root = if ($env:CLAUDE_PROJECT_DIR) { $env:CLAUDE_PROJECT_DIR } else { (Get-Location).Path }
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
    [Console]::Error.WriteLine("Le hook Stop a lancé 'cargo check --workspace --all-targets' : la compilation échoue.")
    [Console]::Error.WriteLine("Corrige ces erreurs avant de terminer (extrait, 60 premières lignes) :")
    [Console]::Error.WriteLine((($out -split "`n") | Select-Object -First 60) -join "`n")
    exit 2
}
exit 0
