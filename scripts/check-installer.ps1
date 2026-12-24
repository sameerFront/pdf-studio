<#
.SYNOPSIS
  Installs PDF Studio silently, starts it, checks that its window and web view come up and
  that the bundled QPDF runs, then uninstalls. Meant for a computer that never had PDF Studio
  (the CI runner); refuses to run where it is installed, so it cannot touch a real installation.
#>
param([Parameter(Mandatory)][string]$Setup, [string]$Screenshot = 'first-start.png')
$ErrorActionPreference = 'Stop'
$data = Join-Path $env:LOCALAPPDATA 'app.pdfstudio.desktop'
$entry = { Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* -ErrorAction SilentlyContinue | Where-Object DisplayName -like 'PDF Studio*' }
if ((& $entry) -or (Test-Path $data)) { throw 'PDF Studio is or was installed for this user: use another computer.' }
$dir = Join-Path $env:LOCALAPPDATA 'pdfstudio-install-check'
$p = Start-Process $Setup -ArgumentList '/S', "/D=$dir" -PassThru -Wait
if ($p.ExitCode -ne 0) { throw "installer exit code $($p.ExitCode)" }
$exe = Join-Path $dir 'pdf-studio.exe'
if (-not (Test-Path $exe)) { throw 'pdf-studio.exe was not installed' }
Write-Host "PASS installed $((Get-Item $exe).VersionInfo.ProductVersion)"
$qpdf = Get-ChildItem $dir -Recurse -Filter qpdf.exe | Select-Object -First 1
# Read everything: Select-Object -First stops the program early and falsifies its exit code.
$v = @(& $qpdf.FullName --version)
if ($LASTEXITCODE -ne 0) { throw "bundled QPDF does not run: exit code $LASTEXITCODE" }
Write-Host "PASS $($v[0])"
$app = Start-Process $exe -PassThru
try {
  $end = (Get-Date).AddSeconds(60)
  do {
    Start-Sleep -Milliseconds 500
    $app.Refresh()
    if ($app.HasExited) { throw "the app closed by itself, exit code $($app.ExitCode)" }
    $web = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -like '*app.pdfstudio.desktop*' -and $_.CommandLine -like '*--type=renderer*' })
  } until (($app.MainWindowTitle -and $web.Count) -or (Get-Date) -gt $end)
  if (-not $app.MainWindowTitle -or -not $web.Count) { throw "no window: title '$($app.MainWindowTitle)', web views $($web.Count)" }
  Start-Sleep -Seconds 5
  try {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $img = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($img).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
    $img.Save((Join-Path (Get-Location) $Screenshot))
  } catch { Write-Host "no screenshot: $_" }
  $app.Refresh()
  if ($app.HasExited) { throw 'the app closed by itself' }
  if (-not (Get-ChildItem $data -Recurse -Filter *.sqlite* ) -and -not (Get-ChildItem $data -Recurse -Filter *.db)) { throw 'the app did not create its settings' }
  Write-Host "PASS window '$($app.MainWindowTitle)' with web view; settings created"
} finally {
  if (-not $app.HasExited) { [void]$app.CloseMainWindow(); if (-not $app.WaitForExit(10000)) { $app.Kill(); $app.WaitForExit() } }
}
# A silent uninstall gives up while Windows still counts the app that was just closed as running.
Start-Sleep -Seconds 3
Start-Process (Join-Path $dir 'uninstall.exe') -ArgumentList '/S' -Wait
$end = (Get-Date).AddSeconds(30)
while (((Test-Path $exe) -or (& $entry)) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 500 }
if ((Test-Path $exe) -or (& $entry)) { throw 'uninstall left the app behind' }
Write-Host 'PASS uninstalled'
