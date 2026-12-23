<#
.SYNOPSIS
  Builds the release app and the unsigned NSIS/MSI installers, then prints sizes and
  SHA-256 checksums of the artifacts. Does not sign or publish anything.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$bun = (Get-Command bun -ErrorAction SilentlyContinue).Source
if (-not $bun) { $bun = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter bun.exe | Select-Object -First 1).FullName }
& (Join-Path $PSScriptRoot 'verify-engines.ps1')
node scripts/generate-notices.mjs
& $bun run tauri build
$bundle = Join-Path $root 'target\release\bundle'
Get-ChildItem $bundle -Recurse -Include *.exe, *.msi | ForEach-Object {
  [pscustomobject]@{ File = $_.FullName.Substring($root.Length + 1); MB = [math]::Round($_.Length / 1MB, 2); SHA256 = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower() }
} | Format-List
