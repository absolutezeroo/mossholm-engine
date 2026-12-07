# Variante PowerShell de protect-files.sh (même logique). Non activée par défaut :
# voir README.md, section « Windows », pour l'utiliser à la place de la version bash.
# Sémantique : exit 0 = pas d'objection ; exit 2 = blocage, stderr renvoyé à Claude.
$ErrorActionPreference = 'Stop'
try { $data = [Console]::In.ReadToEnd() | ConvertFrom-Json } catch { exit 0 }
$file = $data.tool_input.file_path
if ([string]::IsNullOrEmpty($file)) { exit 0 }

function Normalize([string]$p) { return (($p -replace '\\', '/') -replace '/+', '/') }
$path = Normalize $file
$rootRaw = if ($env:CLAUDE_PROJECT_DIR) { $env:CLAUDE_PROJECT_DIR } else { (Get-Location).Path }
$root = (Normalize $rootRaw).TrimEnd('/')
$rel = if ($path.StartsWith("$root/", [StringComparison]::OrdinalIgnoreCase)) { $path.Substring($root.Length + 1) } else { $path }
$allow = ",$($env:CLAUDE_ALLOW_PROTECTED),"

function Test-Allowed([string]$key) { return $allow.Contains(",$key,") }
function Block([string]$msg) {
    [Console]::Error.WriteLine("Fichier protégé : $rel")
    [Console]::Error.WriteLine($msg)
    exit 2
}

$p = "/$rel"
if ($p -like '*/.env.example') { exit 0 }
if ($p -like '*/.env' -or $p -like '*/.env.*' -or $p -like '*/secrets/*') {
    Block "Les secrets ne se lisent ni ne s'écrivent par un agent. Demande à l'utilisateur de faire la modification."
}
if ($p -like '*/Cargo.lock' -and -not (Test-Allowed 'lock')) {
    Block "Ne modifie pas Cargo.lock à la main : utilise 'cargo add', 'cargo update -p <crate>' ou laisse cargo le régénérer."
}
if ($p -like '*/.github/workflows/*' -and -not (Test-Allowed 'workflows')) {
    Block "Les workflows CI ne se modifient que sur demande explicite de l'utilisateur (CLAUDE_ALLOW_PROTECTED=workflows)."
}
if (($p -like '*/.claude/settings.json' -or $p -like '*/.claude/hooks/*') -and -not (Test-Allowed 'agent-config')) {
    Block "La configuration des hooks et permissions est réservée à l'humain (CLAUDE_ALLOW_PROTECTED=agent-config)."
}
if ($p -like '*/.claude/skills/*') {
    Block "'.claude/skills' est une copie générée : modifie '.agents/skills/' puis lance 'cargo xtask sync-skills'."
}
if ($p -like '*/migrations/*.sql' -and -not (Test-Allowed 'migrations')) {
    & git -C $rootRaw cat-file -e "HEAD:$rel" 2>$null
    if ($LASTEXITCODE -eq 0) {
        Block "Cette migration est déjà commitée (donc potentiellement appliquée). Crée une nouvelle migration avec 'sqlx migrate add -r <nom>'."
    }
    if ($rel -eq $path -and (Test-Path -LiteralPath $file)) {
        Block "Impossible de vérifier si cette migration est commitée ; crée plutôt une nouvelle migration."
    }
}
exit 0
