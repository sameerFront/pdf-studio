# Release process (Windows)

1. `powershell -File scripts/doctor.ps1` — prerequisites.
2. `powershell -File scripts/test-all.ps1` — full quality gate (must exit 0).
3. `node tests/desktop/run.mjs` after `bun run tauri build --debug --no-bundle --features e2e` — real desktop E2E.
4. `powershell -File scripts/build-windows.ps1` — verifies engines, regenerates notices, builds NSIS + MSI, prints sizes and SHA-256.
5. Install/launch/uninstall test of the NSIS installer (silent: `setup.exe /S /D=<folder>`, `uninstall.exe /S`).

6. Publish: update `docs/release-notes.txt` before building (shown in the app), then attach **both** files from `target/release/publish` (`PDF-Studio-Setup-<version>.exe` and `latest.json`) to a GitHub release tagged `v<version>` that is marked *latest*. Installed apps read `releases/latest/download/latest.json`; a latest release without that file means no updates are offered.

## Updater key
- Private key: `%USERPROFILE%\.tauri\pdf-studio-updater.key` on the owner's computer, outside the repository. The public key is in `src-tauri/tauri.conf.json`.
- **Back it up.** Without it, installed apps cannot be updated any more (users would have to install a new version by hand). Anyone who has it and can edit the GitHub releases could ship an update, so never share or commit it.

## Testing an update
Build an older test version that reads a local server first, then run the test (it refuses to start when PDF Studio is installed):
```powershell
bun run tauri build --bundles nsis --config tests/desktop/update-test.json
```
```powershell
node tests/desktop/update.mjs "target/release/bundle/nsis/PDF Studio_0.5.9_x64-setup.exe" <new version>
```
Never publish that test build. After publishing, run it again with `--live` to test the GitHub release.

## Not yet available
- **Code signing**: no certificate configured; installers are unsigned (SmartScreen warnings). Windows signing needs its own certificate, separate from the updater key.
- **Offline WebView2**: the installer uses the WebView2 download bootstrapper; for offline installs switch `bundle.windows.webviewInstallMode` to `offlineInstaller` (larger installer).
- **Full installer** with Tesseract/LibreOffice: not built; redistribution review pending. Users install those engines separately (docs/ENGINES.md).
- **Publishing**: nothing is published or pushed by these scripts.
