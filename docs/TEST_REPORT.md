# Test report

Run date: 2026-11-28 (signature work re-run 2026-11-29), Windows 11 Home 10.0.26300 x64 (development machine, not a clean VM). All numbers below come from commands executed in this session.

## 0.7.1 (2026-12-24)
| Check | Result |
|---|---|
| `cargo test --workspace --locked` | 130 passed, 0 failed (tests needing a flag or a private picture do nothing without it) |
| clippy, rustfmt, ESLint, Prettier, vue-tsc | clean |
| Vitest / Playwright (mocked backend) | 24 / 20 passed |
| Desktop E2E (`run.mjs`, real app) | 16 passed; new: a picture of a table saved as Word contains a real table |
| GitHub run 51493090455 (`windows-latest`) | all 4 jobs green, including install, start and uninstall on another computer |
| Update test (`update.mjs`, 0.5.9 test build to 0.7.1) | first run lost the connection to the app window; second run passed: tampered and replayed updates refused, genuine one installed |
| Update after publishing (`update.mjs --live`, released 0.7.0 to 0.7.1) | 4 of 5 runs passed; the first run, right after publishing, failed and its message was not kept, so the cause is unknown |
| Installer check, repeated locally | without a pause after closing the app, 1 of 3 silent uninstalls removed nothing (a repeat removed everything); with a 3-second pause, 5 of 5 passed. The check now waits |

`image_text_is_saved_in_every_format`: an English and an Arabic page with tables, saved as txt, docx, pdf, xlsx and html; Word and Excel read back by LibreOffice, the PDF by PDFium and QPDF, and its picture compared with the original. A real scanned Arabic letter (private, not in the repository) gave the same words in txt, docx, xlsx and html. Microsoft Office was not used.

## 0.7.0 (2026-12-24)
| Check | Result |
|---|---|
| `cargo test --workspace --locked` | 127 passed, 0 failed (LibreOffice, Tesseract, veraPDF, Edge and OpenSSL present; 4 engine-install network tests and 1 timestamp network test do nothing without their flag) |
| `signatures.rs` with `PDF_STUDIO_NETWORK_TESTS=1` | 9 passed, including real DigiCert and Sectigo timestamps trusted by Windows |
| clippy `-D warnings`, `cargo fmt --check`, ESLint, Prettier, vue-tsc | clean |
| Vitest | 24 passed |
| Playwright (mocked backend) | 19 passed: 9 app flows and 10 interactive screens (viewer, organizer, crop, visual signature, redact, compare, editor resize, signature stamp, table columns, signature check) |
| Desktop E2E (`run.mjs`, real app) | 15 passed; new: redaction with selectable text, saved file read back without the redacted word |
| GitHub run 51483835014 (`windows-latest`) | all 4 jobs green; tests needing LibreOffice, Tesseract or veraPDF are skipped there; the installer was installed, started (window seen in the screenshot) and uninstalled on a separate runner |
| Update before publishing (`update.mjs`, local server) | tampered and replayed updates refused, genuine 0.7.0 installed |
| Update after publishing (`update.mjs --live`) | the released 0.6.0 updated itself to 0.7.0 from GitHub and restarted |

What each new feature was checked with: bookmarks and font subsetting by re-reading the files with lopdf, QPDF and PDFium; merged cells by LibreOffice read-back; the stamp by rendering pages rotated 0/90/270°; revocation with a local test authority (good, revoked, no answer).

Not covered: revocation against a public authority; LibreOffice's blocked web access in the automatic test (that test also passes without the setting; the setting itself was confirmed by hand with a direct web address); resizing inside the real window (browser test only); the MSI installer.

## 0.6.0 — signed updates (2026-12-24)
| Check | Result |
|---|---|
| `cargo test --workspace --locked` | 115 passed, 0 failed (the network-dependent engine tests do nothing without their flags) |
| clippy `-D warnings`, `cargo fmt --check`, ESLint, Prettier, vue-tsc, Vitest | clean / exit 0 |
| Playwright (mocked IPC) | 9 passed, including: no update request before consent |
| Desktop E2E (`run.mjs`) | 14 passed |
| Real update (`update.mjs`, installed 0.5.9 test build, local server, the 0.6.0 release installer) | asks before contacting anything; installer with one changed byte refused; genuine 0.6.0 installer announced as 9.9.9 refused; genuine update installed, one uninstall entry (0.6.0), app restarted |

Not tested: a clean Windows machine, updating the MSI installation, cancelling a real download (mocked only), updating behind a proxy.

## Quality gate (final run)
| Command | Exit | Result |
|---|---|---|
| `bun install --frozen-lockfile` | 0 | 330 installs, no changes |
| `bun run lint` (ESLint 10) | 0 | 0 problems |
| `bun run format:check` (Prettier) | 0 | all files formatted (after one fix during the run) |
| `bun run typecheck` (vue-tsc, TS 6.0.3) | 0 | 0 errors |
| `bun run test:unit` (Vitest 5.1.2, jsdom) | 0 | **21 passed**, 0 failed |
| `bun run test:e2e` (Playwright 1.65.1 on system Edge, **mocked IPC**) | 0 | **8 passed**, 0 failed |
| `bun run build` (Vite 8.4) | 0 | built |
| `cargo fmt --all -- --check` | 0 | clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 | clean |
| `cargo clippy -p pdf-studio --all-targets --features e2e --locked -- -D warnings` | 0 | clean |
| `cargo test --workspace --locked` | 0 | **113 passed**, 0 failed, re-run 2026-12-24 for 0.5.0 (optional engines, Edge, OpenSSL and veraPDF present; the 4 network tests in `tests/install.rs` are no-ops without `PDF_STUDIO_NETWORK_TESTS=1` and were run separately, below) |
| `node tests/desktop/run.mjs` (tauri-driver 2.2.0 + msedgedriver 158.0.4370.45, real app) | 0 | **14 passed**, 0 failed |
| `scripts/verify-engines.ps1` | 0 | all 13 bundled engine files match manifest SHA-256 |
| `bun run tauri build` | 0 | NSIS + MSI produced |

## Rust tests by suite
| Suite | Tests | Kind |
|---|---|---|
| `pdf-engine` unit | 28 | ranges, process redaction, text shaping (Arabic joining, bidi, wrap), display↔user mapping for 0/90/180/270, TIFF frames, compare alignment |
| `pdf-engine/tests/organize.rs` | 11 | real QPDF + PDFium: merge, split, remove, extract, rotate, duplicate, reverse, insert, organize, mixed geometry, cancellation |
| `pdf-engine/tests/tools.rs` | 11 | images↔PDF, text→PDF (EN/AR — Arabic words now asserted to extract intact), PDF→images/text, extract images, protect/unlock/permissions, metadata, watermark/page numbers/header-footer/crop, editor items + visual signature, compress/repair/flatten |
| `pdf-engine/tests/advanced.rs` | 4 | forms, redaction canaries, compare, HTML offline isolation |
| `pdf-engine/tests/install.rs` (with `PDF_STUDIO_NETWORK_TESTS=1`, run 2026-11-29) | 4 | **Real installs into a temporary Programs folder:** Temurin JRE downloaded, SHA-256-checked, extracted (`java -version` 21.0.13), veraPDF installed by its IzPack installer and used to validate a file with that Java, re-install refused (folder exists), Remove deletes both folders. With `PDF_STUDIO_RUN_INSTALLERS=1`: LibreOffice MSI (376 MB) administratively unpacked, `soffice --version` = 26.8.3, Remove deletes it, nothing registered in Windows; Tesseract install refused before any download because a Tesseract is registered on this machine (see below). With `PDF_STUDIO_BIG_DOWNLOADS=1`: Tesseract installer, eng/ara data and LibreOffice MSI downloaded and verified. Cancel during the LibreOffice download stops curl and leaves no file |
| `pdf-engine/src/install.rs` (unit) | 6 | pinned URLs are HTTPS with 64-hex hashes; checksum mismatch deletes the file; zip `..` path refused; IzPack XML escaping; existing folder never overwritten; unmarked folder never removed; unknown engine refused; plans list hosts/sizes |
| `pdf-engine/tests/textedit.rs` | 3 | Helvetica (non-embedded) run edited in the original font: PDFium text exact, page 2 unchanged, old text absent from the raw file (orphan streams pruned), QPDF check, overlap warning, stale edit refused; Chromium page: subset letters keep the font, new letters + Arabic use embedded Noto (Arabic letters all extracted), untouched line unchanged, QPDF check, result re-editable; PDF Studio text→PDF edited in its font; invisible OCR text listed but refused; empty edit list refused |
| `pdf-engine/tests/pdfa.rs` | 3 | veraPDF 1.30.4 PDF/A-2b: lopdf fixture (starts non-compliant with 6.2.11.4.1, ends compliant, Arial embedded, text unchanged), Arabic text→PDF, images→PDF, password-protected input, Edge HTML, LibreOffice RTF — each converted, then the delivered file re-validated; synthetic JavaScript OpenAction + Movie + appearance-less Text + Launch link + interpolated image → all removed/fixed and compliant; DeviceCMYK page → refused with 6.2.4.3, no file written |
| `pdf-engine/tests/reconstruct.rs` | 5 | Edge-made report PDF → DOCX: Heading1, one `w:p` per wrapped paragraph, 1 table / 4 rows, picture, `w:bidi`; **LibreOffice** text export contains heading, both paragraphs, table cells, both columns in order and the Arabic sentence. → XLSX: numeric `<v>1250</v>`, `<v>-40</v>`, percent 0.125, no `<f>`; LibreOffice CSV `Region,Units,Share` / `North,1250,12.5%` / `West,-40,0.4%`; text mode; no-table PDF refused. → PPTX: one slide per page, text boxes + background picture, LibreOffice Impress PDF export contains the text; image-only mode has no text boxes. Arabic text→PDF → DOCX → LibreOffice: every line in logical order. Scanned PDF: Word and editable PPTX refused with an OCR hint, image-only PPTX allowed |
| `pdf-engine/tests/signatures.rs` | 5 | Windows CNG signing with OpenSSL-generated test PKI (CA, RSA-2048, ECDSA P-256, self-signed, encryption-only key usage; AES-256 and legacy 3DES/SHA-1 PKCS#12): every produced signature verified independently with `openssl cms -verify`; QPDF check; PDFium sees the signature; tampered content → modified, flipped signature byte → bad signature, appended bytes → changes after signing, no anchor → untrusted, claimed after expiry → expired, verified after expiry → expired-now flag; second signature keeps the first intact; xref-stream input; wrong password, cert-only PKCS#12, non-PKCS#12, encrypted input and multi-line reason rejected |
| `pdf-engine/tests/optional_engines.rs` | 4 | Tesseract 5.4.0: OCR PDF (EN word recall 1.00, text pages skipped, appearance unchanged), scanned PDF→text (EN 1.00 / AR 1.00), Arabic searchable layer, image→text (1.00); LibreOffice 26.8.3.1: RTF, 2-page DOCX with Arabic, XLSX values |
| `pdf-studio` (app) | 20 | grants, commit, storage/migrations, job state machine, request parsing, availability, error mapping, URL allow-list, date, 7 native pipeline tests (incl. digital signature: certificate password absent from retry snapshot, wrong password fails without output), 45 contract samples |

## Desktop E2E (real WebView2 window, real IPC, real engines)
Built with `bun run tauri build --debug --no-bundle --features e2e`; the `e2e` feature only replaces native file dialogs with a fixture-folder adapter and is not part of release builds.
1. App boots; `tool_availability` and `list_engines` via real IPC (QPDF 12.4.2 available; every tool available on this fully equipped machine) — PASS
2. Merge vertical slice through the UI: drop B.pdf, A.pdf → choose output → Start → completed; QPDF confirms 3 pages and content order B1, A1, A2; source SHA-256 unchanged — PASS
3. Split via UI: 5 pages by 2 → files with 2, 2, 1 pages (QPDF) — PASS
4. Protect via UI with typed passwords: output requires a password and uses AES-256 (QPDF `--show-encryption`) — PASS
5. Arabic: language switch → `dir=rtl`, Arabic strings, language persisted in SQLite — PASS
6. Edit original text through the UI: click the "P1" run, type "Q9 edited", apply, save → QPDF content shows the new string, "(P1)" gone, other pages intact — PASS
7. Word→PDF through the UI with LibreOffice (1-page PDF verified by QPDF) — PASS
8. Certificate signature through the UI (fixture .pfx via the e2e input queue, typed password and reason) → OpenSSL verifies the CMS over the /ByteRange bytes, output starts with the unmodified source bytes; Verify screen shows signer, "Signer not verified", "Unchanged since signing", "Not trusted", reason and "Not checked (offline)" — PASS
9. PDF → Word through the UI (Five.pdf): job report "5 paragraph(s)", LibreOffice converts the DOCX to text containing P1…P5 in order — PASS
10. Remove pages (visual): 5 thumbnails; trash click marks page 2 with the red X, second click restores it; pages 2 and 4 marked → field shows "2, 4"; QPDF output keeps P1, P3, P5 — PASS
11. Pink and Blue themes: root class and body colour change in the real window, choice persisted in SQLite; Dark/System restore — PASS
12. PDF/A-2b through the UI (Five.pdf) → job completed; the saved file is validated again by running veraPDF outside the app: compliant — PASS
13. OCR tool enabled once Tesseract is installed — PASS
14. Engines page: `engine_install_plans` via real IPC lists tesseract/libreoffice/verapdf (LibreOffice from download.documentfoundation.org, 376,311,808 bytes); no Install button for engines present; `install_engine` for an unknown engine and `remove_engine` for a folder PDF Studio did not create are refused — PASS
Screenshots captured from the real window: `docs/screenshots/home-en.png`, `merge-completed-en.png`, `home-ar.png`, `digital-signature-en.png`, `verify-signature-en.png`, `pdf-to-word-en.png`, `remove-pages-en.png`, `theme-pink.png`, `theme-blue.png`, `pdf-to-pdfa-en.png`, `edit-text-en.png`, `engines-en.png`.

## Installer / packaging
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/PDF Studio_0.1.0_x64-setup.exe` | 13.23 MiB | `5f37b84a46c74b5911454cc16fdb7aebf1acd98f34c7c151d282b0bb6e479c00` |
| `target/release/bundle/msi/PDF Studio_0.1.0_x64_en-US.msi` | 16.79 MiB | `faa507d2eddba6e29c1064cacc9966f2957d3bff5655473482df2710413df922` |
| `PDF-Studio-0.1.0-win-x64.zip` (setup.exe + READ-ME-FIRST + notices) | 13.22 MiB | `045c79e6542f9e4305bea9aa9de4fe7c68a31cde8456f7108d421e5cae8bc029` |

Size optimization (release profile `opt-level = "s"`, LTO, 1 codegen unit, strip; opt-level 3 kept for image/compression crates; UI fonts trimmed to 9 woff2 subsets): exe 28.3 → 18.98 MB, NSIS 15.31 MB → 13.23 MiB, MSI 19.70 MB → 16.79 MiB, installed size ~45 → 35.5 MB. Re-check after the change: silent install exit 0, window shown in 0.45 s and responding, main process 43.7 MB, silent uninstall exit 0 with 0 files left. **Not re-run on the optimized release binary:** the cargo and desktop E2E suites (those run debug/test profiles); the release-profile change alters only compiler optimization settings.

- NSIS silent per-user install into a test folder: exit 0; payload contains app, QPDF (+LICENSE/NOTICE/Artistic-2.0), PDFium (+licenses), notices. Installed app window "PDF Studio" appeared in 1.62 s (2.05 s on the first cycle), responding; bundled QPDF probe OK. Silent uninstall: exit 0; no files, uninstall registry entry or Start-menu shortcut left. App data (`%LOCALAPPDATA%\app.pdfstudio.desktop`, settings DB) is retained by design.
- Memory at idle after launch (first cycle): main process 44.1 MB working set; the app's WebView2 processes 321.3 MB total. This exceeds the plan's aspirational 150–250 MB budget; no optimization was attempted.
- **MSI**: built, not installed. **Unsigned** (no code-signing certificate): SmartScreen will warn. WebView2 bootstrapper mode is "download" (not an offline WebView2 installer).
- The Tauri bundler itself downloaded NSIS (`nsis_tauri_utils`) and WiX 3.14 toolsets from GitHub with hash validation during `tauri build`.

### 0.2.0 (2026-11-29)
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/PDF Studio_0.2.0_x64-setup.exe` | 13.70 MiB | `28058779e5164517f793dc05553077b05afabeea789186ee05e1743fb808dbf5` |
| `target/release/bundle/msi/PDF Studio_0.2.0_x64_en-US.msi` | 17.38 MiB | `9ad9fab7e59d97790f786d5b420ef30f27cc746a570a26a523745c489ec5e36d` |
| `PDF-Studio-0.2.0-win-x64.zip` (setup.exe + READ-ME-FIRST + notices) | 13.69 MiB | `858a25d374db6d4390d0c59307749fd42bdb16f831edb5a7f72d8b8048e375b4` |

Upgrade test (silent, test folder): 0.1.0 installed (exit 0, window shown, file version 0.1.0) → 0.2.0 installer over it (exit 0; one uninstall entry, now 0.2.0; window shown, file version 0.2.0; settings database present and unchanged) → silent uninstall (exit 0, 0 files and no uninstall entry left). Installed size 36.9 MB. MSI not install-tested.

### 0.2.1 (2026-11-29)
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/PDF Studio_0.2.1_x64-setup.exe` | 13.71 MiB | `81ca91922b2c448405791df694d6dadaf81fdc561c0d56990add9dae2d0c4a21` |
| `PDF-Studio-0.2.1-win-x64.zip` | 13.70 MiB | `210af713fa641af60d3d639a71cac784d5a0374bb84ba7d4b1b4fcccc2ad6d6a` |

Upgrade test: 0.2.0 installed and launched → 0.2.1 over it (exit 0, one uninstall entry at 0.2.1, window shown, file version 0.2.1) → silent uninstall clean.

### 0.3.0 (2026-11-29)
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/PDF Studio_0.3.0_x64-setup.exe` | 13.79 MiB | `d6bc80fd3cc7f101d488cc49878904987325f91d04037ea36f2f3f910a9d9ba2` |
| `PDF-Studio-0.3.0-win-x64.zip` | 13.78 MiB | `b7e4f0b9c578363b3e2459519c26241e8ab3d53bb29922b588a9b0547f692294` |

Upgrade test: 0.2.1 installed and launched → 0.3.0 over it (exit 0, one uninstall entry at 0.3.0, window shown, file version 0.3.0) → silent uninstall clean. Installed size 37.2 MB.

### 0.4.0 (2026-11-29)
| Artifact | Size | SHA-256 |
|---|---|---|
| `target/release/bundle/nsis/PDF Studio_0.4.0_x64-setup.exe` | 13.84 MiB | `9c6399bdfcfca318de5405c9a06b9d0d111869be0df4a0f06a3486df2729d4f2` |
| `target/release/bundle/msi/PDF Studio_0.4.0_x64_en-US.msi` | 17.59 MiB | not installed (MSI install test not run) |
| `PDF-Studio-0.4.0-win-x64.zip` | 13.83 MiB | `1e4d87c5539ba0fe8e761b95a959c75f4c67682e903be064ba482e0c3f64f26f` |

Upgrade test: 0.3.0 installed silently → 0.4.0 over it (exit 0, one uninstall entry at 0.4.0, window "PDF Studio" shown, file version 0.4.0) → silent uninstall clean (no entry, no folder). Installed size 38.3 MB.

## NOT RUN / not covered
- **Tesseract install button not executed end to end on this machine.** A first run of the real UB Mannheim installer (silent, current-user) showed that, because a Tesseract is already registered here, the installer starts the existing installation's uninstaller first (its `.onInit` does this with `/SD IDYES`). That run was stopped by the owner (Cancel) before anything was removed; the Program Files Tesseract still works (5.4.0, ara/eng/osd). The installer is now refused whenever a Tesseract is registered in Windows, so the full install path (UAC prompt → install → language data → Remove via its uninstaller) is untested and only expected to run on machines without Tesseract. Observed afterwards: Windows' uninstall entry for Tesseract points to `%LOCALAPPDATA%\Programs\Tesseract-OCR	esseract-uninstall.exe`; not changed by us.
- Engine installs were tested into a temporary folder, not through the Install button of the release app on a clean machine.
- powerpoint-to-pdf: no PPTX fixture (same LibreOffice path as Word/Excel, which are verified).
- OCR accuracy is measured as word recall on clean synthetic scans, plus one real scanned Arabic letter compared by eye (0.5.0): all printed lines, dates and times correct. On that page a handwritten reference number was marked `[?]`, a partly handwritten date crossed by a signature was missing, and a faint stamp was only partly read. Lone Arabic-Indic numbers can also be marked `[?]`. No larger corpus was measured.
- The Tesseract-only fallback for computers without the Windows Arabic recognizer was not run in 0.5.0 (it is the 0.4.0 code path).
- No clean-VM installation, no Windows 10 test, no MSI install test.
- No performance/benchmark suite (1,000-page fixtures, peak memory): only the start-up and idle-memory measurement above.
- No automated UI tests for viewer rendering, organizer, editor, sign, crop, redact, compare screens (engine operations are covered by Rust tests).
- No `cargo audit` / JS audit (tools not installed).
- Playwright tests use a mocked backend and are presentation evidence only.
- PDF → Office: verified on controlled fixtures only (browser-made report, generated Arabic text, simple labelled pages). Not opened in Microsoft Word/Excel/PowerPoint (not installed) — LibreOffice is the independent reader. No corpus of real-world PDFs (magazines, scientific papers, invoices from many producers) was measured; complex layouts, merged table cells, footnotes, vector charts and text in form XObjects will degrade.
- Signatures: not opened in Adobe Acrobat/Reader (not installed); no certificate from a public CA (only test PKI and the Windows-root code path); no smart-card/Windows-store certificates; DocMDP P=1 refusal is implemented but has no fixture.
- The 0.1.0 artifacts listed above predate signatures and PDF → Office; the 0.2.0 artifacts below contain them.

## Final QA table
```
Tool ID              | Engine/version              | Unit | Real integration | Desktop E2E | Output evidence                         | Status       | Blocker
merge-pdf            | QPDF 12.4.2 + PDFium 8179   | yes  | pass             | pass        | page text order, SHA-256 of sources     | verified     | -
split-pdf            | QPDF 12.4.2                 | yes  | pass             | pass        | page counts 2,2,1                       | verified     | -
organize-pdf         | QPDF 12.4.2                 | -    | pass             | -           | labels + /Rotate                        | verified*    | UI not automated
remove/extract/rotate/duplicate/reverse/insert | QPDF | yes | pass         | -           | labels, rotations, sizes                | verified     | -
images-to-pdf        | printpdf 0.13 + image 0.25  | yes  | pass             | -           | orientation, pixel colours              | verified     | -
text-to-pdf          | lopdf 0.47 + rustybuzz 0.20 | yes  | pass             | -           | extracted EN text, AR glyphs            | verified     | -
html-to-pdf          | Edge 158 headless           | -    | pass             | -           | text, A4 size, no network/script        | verified     | -
word/excel-to-pdf    | LibreOffice 26.8.3.1        | -    | pass             | pass (Word) | page counts, extracted text/cell values | verified     | -
ppt-to-pdf           | LibreOffice 26.8.3.1        | -    | -                | -           | -                                       | implemented  | no PPTX fixture
pdf-to-images        | PDFium 8179                 | -    | pass             | -           | format + dimensions                     | verified     | -
pdf-to-text          | PDFium 8179                 | -    | pass             | -           | exact text                              | verified     | -
extract-images       | lopdf 0.47                  | yes  | pass             | -           | pixel equality                          | verified     | -
compress/repair/flatten | QPDF + image + PDFium    | -    | pass             | -           | sizes, recovery, annots=0               | verified     | -
protect/unlock/permissions | QPDF 12.4.2           | -    | pass             | pass        | AESv3, flags, wrong password rejected   | verified     | -
edit-metadata/remove-metadata | lopdf + QPDF       | -    | pass             | -           | canary absent, values via parser        | verified     | -
watermark/page-numbers/header-footer/crop/sign/edit | lopdf | yes | pass   | -           | extracted text, render pixels, boxes    | verified*    | UI not automated
fill-pdf-form        | lopdf + PDFium              | -    | pass             | -           | values re-read, render, flatten         | verified     | XFA unsupported
redact-pdf           | PDFium 8179                 | -    | pass             | -           | canary absent everywhere                | verified     | rasterizes
compare-pdf          | PDFium 8179                 | yes  | pass             | -           | inserted/deleted/changed                | verified*    | UI not automated
ocr-pdf/image-to-text/scanned-pdf-to-text | Tesseract 5.4 | - | pass        | enabled     | EN/AR word recall 1.00, page order      | verified     | -
digital-signature    | CNG + cms 0.2               | yes  | pass             | pass        | openssl cms -verify, QPDF, PDFium count  | verified     | invisible, no timestamp
verify-signature     | ring 0.17 + cms 0.2         | yes  | pass             | pass        | 8 status fixtures                       | verified     | revocation not checked
pdf-to-word          | PDFium + own OOXML          | yes  | pass             | pass        | LibreOffice text read-back, structure    | verified*    | approximate layout
pdf-to-excel         | PDFium + own OOXML          | yes  | pass             | -           | LibreOffice CSV, typed cells             | verified*    | merged cells
pdf-to-powerpoint    | PDFium + own OOXML          | -    | pass             | -           | LibreOffice Impress read-back            | verified*    | shapes in background
edit-original-text   | lopdf interpreter + PDFium  | yes  | pass             | pass        | PDFium extraction, raw bytes, QPDF       | verified*    | single-line runs
pdf-to-pdfa          | QPDF + lopdf + veraPDF 1.30.4 | yes | pass             | pass        | veraPDF compliant (+ re-validation)      | verified*    | 2b only; CMYK refused
```
`verified*` = engine operation verified with real engines; the dedicated interactive screen has no automated UI test.
