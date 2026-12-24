# PDF Studio

An offline, local-first desktop PDF toolkit (the only network uses are engine downloads you start yourself, the check for new versions if you agree, and signature timestamps or revocation checks if you tick them) for Windows (Tauri 2 + Rust + Vue 3). No account, no upload, no tracking. English and Arabic (RTL) user interface, light/dark/system themes.

> Status: development build. See [docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) for exactly which tools are implemented and verified, and [docs/TEST_REPORT.md](docs/TEST_REPORT.md) for the tests that were actually run.

## Download
Get `PDF-Studio-Setup-<version>.exe` from the [latest release](https://github.com/sameerFront/pdf-studio/releases/latest) and run it (Windows 10/11 x64, no administrator rights). From 0.6.0 the app can update itself (it asks first). Older versions: run the newer installer, it replaces the old version and keeps your settings. The installer is not code-signed, so SmartScreen may warn: More info → Run anyway.

## Tool availability (this build)
| Category | Available (real engine execution, verified outputs) | Disabled with reason |
|---|---|---|
| Organize | merge, split, organize pages, remove, extract, rotate, duplicate, reverse, insert | — |
| Convert to PDF | images → PDF, text → PDF (Arabic), HTML → PDF (offline, Edge), Word/Excel/PowerPoint → PDF (requires LibreOffice) | Office tools are disabled when LibreOffice is missing |
| Convert from PDF | PDF → images (PNG/JPG/WEBP/TIFF), PDF → text, extract embedded images, **PDF → Word / Excel / PowerPoint** (editable, approximate layout; scans need OCR first) | — |
| Optimize | compress (lossless + image recompression), repair, flatten, **PDF/A-2b** (requires veraPDF + Java; every result validated by veraPDF) | — |
| Edit | editor (text, image, shapes, freehand, highlight, comment), **edit original text** (in place; font fallback reported), watermark, page numbers, crop, header/footer, metadata, visual signature, redaction (rasterized, optionally with the remaining text selectable), compare, fill forms | — |
| Security | protect (AES-256), unlock, permissions, remove metadata, **digital signature** (certificate .pfx/.p12, Windows; optional visible stamp and trusted timestamp), **verify signatures** (optional online revocation check) | — |
| OCR | OCR PDF, image → text, scanned PDF → text (requires Tesseract; English + Arabic; Arabic also uses the recognizer built into Windows when its Arabic language pack is installed) | disabled when Tesseract is missing |

## Build and run
Prerequisites (checked by `scripts/doctor.ps1`): Rust stable **MSVC** toolchain, Visual Studio C++ build tools + Windows SDK, Bun, WebView2.
```powershell
rustup override set stable-x86_64-pc-windows-msvc
```
```powershell
bun install --frozen-lockfile
```
```powershell
bun run tauri dev
```
```powershell
powershell -File scripts/build-windows.ps1
```
Installers are written to `target/release/bundle/{nsis,msi}` (unsigned).

## Tests
```powershell
powershell -File scripts/test-all.ps1
```
Real-engine Rust tests: `cargo test --workspace`. UI: `bun run test:unit` (Vitest) and `bun run test:e2e` (Playwright on system Edge with a **mocked** backend — presentation only).

## Documentation
[Architecture](docs/ARCHITECTURE.md) · [Decisions](docs/DECISIONS.md) · [Security](docs/SECURITY.md) · [Engines](docs/ENGINES.md) · [Release](docs/RELEASE.md) · [Third-party notices](THIRD_PARTY_NOTICES.md)

## License
PDF Studio is released under the [MIT License](LICENSE). Bundled and third-party components keep their own licenses, see [Third-party notices](THIRD_PARTY_NOTICES.md).
