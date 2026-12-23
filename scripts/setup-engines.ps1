<#
.SYNOPSIS
  (Re)downloads the pinned QPDF and PDFium archives listed in the engine manifest, verifies
  their SHA-256 before extraction and installs them into src-tauri/resources/engines.
  Nothing is executed from the downloaded archives. Requires explicit -Download.
#>
param([switch]$Download)
$ErrorActionPreference = 'Stop'
if (-not $Download) { Write-Host 'Run with -Download to fetch the pinned engine archives (network access).'; exit 0 }
$root = Split-Path -Parent $PSScriptRoot
$engines = Join-Path $root 'src-tauri\resources\engines'
$manifest = Get-Content (Join-Path $engines 'manifest.json') -Raw | ConvertFrom-Json
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("pdfstudio-engines-" + [guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
  foreach ($e in $manifest.engines) {
    $name = Split-Path $e.source -Leaf
    $archive = Join-Path $tmp $name
    Write-Host "Downloading $($e.id) $($e.version)"
    Invoke-WebRequest -Uri $e.source -OutFile $archive -UseBasicParsing
    $hash = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
    if ($hash -ne $e.archiveSha256) { throw "SHA-256 mismatch for $name" }
    $x = Join-Path $tmp "$($e.id)-x"
    New-Item -ItemType Directory $x | Out-Null
    if ($name.EndsWith('.zip')) { Expand-Archive -Path $archive -DestinationPath $x } else { tar -xzf $archive -C $x }
    # reject path traversal / links
    Get-ChildItem $x -Recurse -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } | ForEach-Object { throw "archive contains a link: $($_.FullName)" }
    if ($e.id -eq 'qpdf') {
      $bin = Get-ChildItem $x -Recurse -Filter qpdf.exe | Select-Object -First 1
      $dest = Join-Path $engines 'qpdf'
      New-Item -ItemType Directory -Force $dest | Out-Null
      Get-ChildItem $bin.DirectoryName -Include *.exe, *.dll -File | Copy-Item -Destination $dest -Force
    } else {
      $dest = Join-Path $engines 'pdfium'
      New-Item -ItemType Directory -Force $dest | Out-Null
      Copy-Item (Join-Path $x 'bin\pdfium.dll') $dest -Force
      Copy-Item (Join-Path $x 'LICENSE') $dest -Force
      Copy-Item (Join-Path $x 'VERSION') $dest -Force
      Copy-Item (Join-Path $x 'licenses') $dest -Recurse -Force
    }
  }
} finally {
  Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
& (Join-Path $PSScriptRoot 'verify-engines.ps1')
