<#
.SYNOPSIS
  Verifies the bundled engines against src-tauri/resources/engines/manifest.json (SHA-256)
  and runs a version probe. Exit code 0 = all bundled engines verified.
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$engines = Join-Path $root 'src-tauri\resources\engines'
$manifest = Get-Content (Join-Path $engines 'manifest.json') -Raw | ConvertFrom-Json
$failed = 0
foreach ($e in $manifest.engines) {
  foreach ($p in $e.files.PSObject.Properties) {
    $file = Join-Path $engines $p.Name
    if (-not (Test-Path $file)) { Write-Host "MISSING  $($p.Name)" -ForegroundColor Red; $failed++; continue }
    $hash = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLower()
    if ($hash -ne $p.Value) { Write-Host "MISMATCH $($p.Name)" -ForegroundColor Red; $failed++ }
    else { Write-Host "OK       $($p.Name)" }
  }
}
$q = Join-Path $engines 'qpdf\qpdf.exe'
if (Test-Path $q) { Write-Host ("probe: " + (& $q --version | Select-Object -First 1)) }
foreach ($opt in @("$env:ProgramFiles\Tesseract-OCR\tesseract.exe", "$env:ProgramFiles\LibreOffice\program\soffice.com", "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe")) {
  if (Test-Path $opt) { Write-Host "optional engine present: $opt" } else { Write-Host "optional engine not found: $opt" }
}
if ($failed -gt 0) { Write-Host "$failed problem(s)" -ForegroundColor Red; exit 1 }
Write-Host 'All bundled engines verified.' -ForegroundColor Green
