<#
.SYNOPSIS
  Checks the development prerequisites for PDF Studio on Windows. Installs nothing.
#>
$ok = $true
function Check($name, $cond, $hint) {
  if ($cond) { Write-Host "OK    $name" -ForegroundColor Green }
  else { Write-Host "MISS  $name  -> $hint" -ForegroundColor Yellow; $script:ok = $false }
}
$rust = (Get-Command rustc -ErrorAction SilentlyContinue)
Check 'Rust toolchain' $rust 'install rustup from https://rustup.rs'
if ($rust) {
  $tc = (rustup show active-toolchain) -join ' '
  Check "MSVC toolchain active ($tc)" ($tc -match 'msvc') 'rustup override set stable-x86_64-pc-windows-msvc'
}
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vc = if (Test-Path $vswhere) { & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath } else { $null }
Check 'MSVC C++ build tools' $vc 'Visual Studio Installer -> Desktop development with C++'
Check 'Windows SDK' (Test-Path "${env:ProgramFiles(x86)}\Windows Kits\10\Lib") 'installed with the C++ workload'
$bun = Get-Command bun -ErrorAction SilentlyContinue
if (-not $bun) { $bun = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter bun.exe -ErrorAction SilentlyContinue | Select-Object -First 1 }
Check 'Bun' $bun 'winget install Oven-sh.Bun --scope user'
$wv = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' -ErrorAction SilentlyContinue
Check "WebView2 runtime $($wv.pv)" $wv 'https://developer.microsoft.com/microsoft-edge/webview2/'
Check 'Bundled QPDF' (Test-Path (Join-Path $PSScriptRoot '..\src-tauri\resources\engines\qpdf\qpdf.exe')) 'scripts/setup-engines.ps1 -Download'
Check 'Bundled PDFium' (Test-Path (Join-Path $PSScriptRoot '..\src-tauri\resources\engines\pdfium\pdfium.dll')) 'scripts/setup-engines.ps1 -Download'
Check 'Tesseract (optional)' (Test-Path "$env:ProgramFiles\Tesseract-OCR\tesseract.exe") 'winget install UB-Mannheim.TesseractOCR'
Check 'LibreOffice (optional)' (Test-Path "$env:ProgramFiles\LibreOffice\program\soffice.com") 'winget install TheDocumentFoundation.LibreOffice'
if ($ok) { exit 0 } else { exit 1 }
