# Release process (Windows)

1. `powershell -File scripts/doctor.ps1` — prerequisites.
2. `powershell -File scripts/test-all.ps1` — full quality gate (must exit 0).
3. `node tests/desktop/run.mjs` after `bun run tauri build --debug --no-bundle --features e2e` — real desktop E2E.
4. `powershell -File scripts/build-windows.ps1` — verifies engines, regenerates notices, builds NSIS + MSI, prints sizes and SHA-256.
5. Install/launch/uninstall test of the NSIS installer (silent: `setup.exe /S /D=<folder>`, `uninstall.exe /S`).

## Not yet available
- **Code signing**: no certificate configured; installers are unsigned (SmartScreen warnings). Windows signing and any future Tauri updater signing need separate keys stored outside the repository.
- **Updater**: not configured (no release channel); the app works fully offline without it.
- **Offline WebView2**: the installer uses the WebView2 download bootstrapper; for offline installs switch `bundle.windows.webviewInstallMode` to `offlineInstaller` (larger installer).
- **Full installer** with Tesseract/LibreOffice: not built; redistribution review pending. Users install those engines separately (docs/ENGINES.md).
- **Publishing**: nothing is published or pushed by these scripts.
