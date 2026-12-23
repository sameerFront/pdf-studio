<#
.SYNOPSIS
  Runs the complete quality gate and prints a summary with exit codes.
#>
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$bun = (Get-Command bun -ErrorAction SilentlyContinue).Source
if (-not $bun) { $bun = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter bun.exe | Select-Object -First 1).FullName }
$steps = @(
  @{ n = 'bun install --frozen-lockfile'; c = { & $bun install --frozen-lockfile } },
  @{ n = 'bun run lint'; c = { & $bun run lint } },
  @{ n = 'bun run format:check'; c = { & $bun run format:check } },
  @{ n = 'bun run typecheck'; c = { & $bun run typecheck } },
  @{ n = 'bun run test:unit'; c = { & $bun run test:unit } },
  @{ n = 'bun run test:e2e (mocked IPC)'; c = { & $bun run test:e2e } },
  @{ n = 'bun run build'; c = { & $bun run build } },
  @{ n = 'cargo fmt --check'; c = { cargo fmt --all -- --check } },
  @{ n = 'cargo clippy -D warnings'; c = { cargo clippy --workspace --all-targets --locked -- -D warnings } },
  @{ n = 'cargo test (real engines)'; c = { cargo test --workspace --locked } },
  @{ n = 'verify-engines'; c = { & (Join-Path $PSScriptRoot 'verify-engines.ps1') } }
)
$results = @()
foreach ($s in $steps) {
  Write-Host "==> $($s.n)" -ForegroundColor Cyan
  & $s.c
  $results += [pscustomobject]@{ Step = $s.n; Exit = $LASTEXITCODE }
}
$results | Format-Table -AutoSize
if ($results | Where-Object { $_.Exit -ne 0 }) { exit 1 }
