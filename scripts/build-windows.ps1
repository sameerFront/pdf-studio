<#
.SYNOPSIS
  Builds the release app and the unsigned NSIS/MSI installers, then prints sizes and
  SHA-256 checksums of the artifacts. When the updater key exists
  (%USERPROFILE%\.tauri\pdf-studio-updater.key, never in the repository) it also signs the
  update and writes target\release\publish: the files to attach to the GitHub release.
  Does not publish anything.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$bun = (Get-Command bun -ErrorAction SilentlyContinue).Source
if (-not $bun) { $bun = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter bun.exe | Select-Object -First 1).FullName }
& (Join-Path $PSScriptRoot 'verify-engines.ps1')
node scripts/generate-notices.mjs
$version = (Get-Content (Join-Path $root 'package.json') -Raw | ConvertFrom-Json).version
$key = Join-Path $env:USERPROFILE '.tauri\pdf-studio-updater.key'
if (Test-Path $key) {
  $env:TAURI_SIGNING_PRIVATE_KEY = $key
  if ($null -eq $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) { $env:CI = 'true' }
  $cfg = Join-Path $root 'target\updater-build.json'
  New-Item -ItemType Directory -Force (Split-Path $cfg) | Out-Null
  [IO.File]::WriteAllText($cfg, '{"bundle":{"createUpdaterArtifacts":true}}')
  & $bun run tauri build --config $cfg
} else {
  Write-Host 'Updater key not found: building without a signed update.'
  & $bun run tauri build
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$setup = Join-Path $root "target\release\bundle\nsis\PDF Studio_${version}_x64-setup.exe"
if (Test-Path "$setup.sig") {
  $publish = Join-Path $root 'target\release\publish'
  New-Item -ItemType Directory -Force $publish | Out-Null
  $name = "PDF-Studio-Setup-$version.exe"
  Copy-Item $setup (Join-Path $publish $name) -Force
  $notes = Join-Path $root 'docs\release-notes.txt'
  $manifest = [ordered]@{
    version   = $version
    notes     = [IO.File]::ReadAllText($notes).Trim()
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = @{ 'windows-x86_64' = [ordered]@{
        signature = [IO.File]::ReadAllText("$setup.sig").Trim()
        url       = "https://github.com/sameerFront/pdf-studio/releases/download/v$version/$name"
      }
    }
  }
  [IO.File]::WriteAllText((Join-Path $publish 'latest.json'), ($manifest | ConvertTo-Json -Depth 5))
}
$bundle = Join-Path $root 'target\release\bundle'
Get-ChildItem $bundle -Recurse -Include *.exe, *.msi | ForEach-Object {
  [pscustomobject]@{ File = $_.FullName.Substring($root.Length + 1); MB = [math]::Round($_.Length / 1MB, 2); SHA256 = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower() }
} | Format-List
