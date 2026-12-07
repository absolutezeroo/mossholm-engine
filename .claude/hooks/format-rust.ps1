# Variante PowerShell de format-rust.sh. N'échoue jamais.
$ErrorActionPreference = 'SilentlyContinue'
try { $data = [Console]::In.ReadToEnd() | ConvertFrom-Json } catch { exit 0 }
$file = $data.tool_input.file_path
if ([string]::IsNullOrEmpty($file) -or -not $file.EndsWith('.rs')) { exit 0 }
if (-not (Test-Path -LiteralPath $file)) { exit 0 }
if (-not (Get-Command rustfmt -ErrorAction SilentlyContinue)) { exit 0 }
& rustfmt --edition 2024 $file *> $null
exit 0
