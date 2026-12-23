# Engines

| Engine | Version | Delivery | Used for | Status on the development machine |
|---|---|---|---|---|
| QPDF | 12.4.2 (msvc64) | Bundled `resources/engines/qpdf` (SHA-256 pinned in `manifest.json`) | page assembly, encryption, optimization, repair, overlay, checks | available, verified |
| PDFium | chromium/8179 | Bundled `resources/engines/pdfium` | rendering, text, thumbnails, flatten, redaction, compare | available, verified |
| lopdf 0.47 / printpdf 0.13 / image 0.25 / rustybuzz 0.20 | crates | compiled in | overlays, metadata, forms, image/text conversion, shaping | available |
| Tesseract OCR | 5.4.0.20240606 | external (winget UB-Mannheim.TesseractOCR) + `ara.traineddata` (tessdata_fast) | OCR tools | available, verified |
| LibreOffice | 26.8.3.1 | external (winget TheDocumentFoundation.LibreOffice) | Word/Excel/PowerPoint → PDF | available, verified (RTF/DOCX/XLSX) |
| Microsoft Edge | system | Windows component | HTML → PDF | available |
| Ghostscript | — | not integrated | — | disabled (license gate) |
| veraPDF | 1.30.4 (+ Temurin JRE 21) | external, installable from the Engines page | PDF/A validation | available, verified |

## Installing optional engines
**From the app:** Engines → **Install** next to Tesseract OCR, LibreOffice or veraPDF. A dialog lists the files, their hosts, sizes and licenses and the target folder; after confirmation PDF Studio downloads them, checks size and SHA-256, installs for the current Windows user and refreshes the engine list. Engines installed this way show a **Remove** button.

| Engine | Pinned download | Installed to | How |
|---|---|---|---|
| Tesseract OCR 5.4.0 | `github.com/UB-Mannheim/tesseract` release `tesseract-ocr-w64-setup-5.4.0.20240606.exe` (50.2 MB, SHA-256 as in the winget manifest) + `eng`/`ara` from `tesseract-ocr/tessdata_fast` @87416418 | `%LOCALAPPDATA%\Programs\Tesseract-OCR` | NSIS `/S /CurrentUser /D=…` (Windows may show a permission prompt); its own uninstaller is used by Remove |
| LibreOffice 26.8.3 | `download.documentfoundation.org` `LibreOffice_26.8.3_Win_x86-64.msi` (376 MB, official `.sha256`) | `%LOCALAPPDATA%\Programs\LibreOffice` | administrative MSI unpack (`msiexec /a … /qn TARGETDIR=…`), not registered system-wide |
| veraPDF 1.30.4 | `software.verapdf.org` `verapdf-greenfield-1.30.4-installer.zip` (33.0 MB, GPG-signed release) | `%LOCALAPPDATA%\ProgramseraPDF` | IzPack automated install (CLI pack only) |
| Java (for veraPDF, only if no Java 11+ is found) | Temurin `OpenJDK21U-jre_x64_windows_hotspot_21.0.13.1_2.zip` (49.1 MB, official `.sha256.txt`) | `%LOCALAPPDATA%\Programs\Temurin\jdk-21.0.13.1+2-jre` | zip extraction |

When a pinned version disappears from the vendor's server the download fails with a clear error; install the engine manually instead:
```powershell
winget install --id UB-Mannheim.TesseractOCR -e
```
The UB Mannheim installer offers additional language data; select **Arabic**. Alternatively copy `ara.traineddata` (from the official tesseract-ocr/tessdata repository) into `C:\Program Files\Tesseract-OCR\tessdata`.
```powershell
winget install --id TheDocumentFoundation.LibreOffice -e
```
Then open **Engines → Refresh** in PDF Studio, or choose the program file manually with **Choose program…**.

## Verifying bundled engines
`powershell -File scripts/verify-engines.ps1` checks every bundled file against `src-tauri/resources/engines/manifest.json` and runs a version probe. `scripts/setup-engines.ps1 -Download` re-fetches the pinned archives and verifies their SHA-256 before extracting.

## veraPDF (optional, PDF/A validation)
- Version tested: veraPDF 1.30.4 (Greenfield) on Eclipse Temurin JRE 21.0.13.1+2, both installed per-user under `%LOCALAPPDATA%\Programs` (installer GPG-verified, JRE SHA-256-verified).
- Licence: GPL-3.0+ or MPL-2.0 (dual). Not redistributed with PDF Studio.
- Invocation: Java runtime + `<home>\etc;<home>\bin\*` classpath, main class `org.verapdf.apps.GreenfieldCliWrapper`, `--flavour 2b --format json --maxfailuresdisplayed 1`, file copied into the job workspace, Job-Object containment, 300 s timeout.
