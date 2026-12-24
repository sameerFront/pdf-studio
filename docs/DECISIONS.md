# Architecture & dependency decisions

Each decision records what was chosen, why, and its consequences. Versions are the ones actually resolved in `Cargo.lock` / `bun.lock` on 2026-11-28.

## D-001 Toolchain and environment
- Windows 11 Home 10.0.26300 x64, Rust 1.99.1 (`stable-x86_64-pc-windows-msvc`, set as a **directory override** with `rustup override set`), Visual Studio 2022 Community C++ tools MSVC 14.44.35207 + Windows SDK 10.0.26100 (installed by the user during this session), Bun 1.4.5 (user scope, winget), Node 24.14.0 (used only by helper scripts), WebView2 Runtime 158.0.4370.45.
- The GNU toolchain that was the machine default cannot build this project (its bundled gcc/dlltool cannot compile C or create import libraries), so MSVC is required. See `scripts/doctor.ps1`.

## D-002 Frontend stack versions
- Vue 3.5.46, Vue Router 5.5.3, Pinia 4.1.0, vue-i18n 11.4.24, Vite 8.4.0 (Rolldown bundler, default minifier), Tailwind CSS 4.3.5 via `@tailwindcss/vite`, reka-ui 2.12.0, class-variance-authority, tailwind-merge, @lucide/vue 1.83 (`lucide-vue-next` is deprecated upstream), vue-sonner 2.0.9, SortableJS 1.15.7, pdfjs-dist 6.5.438, zod 4 (available, not yet needed: Rust is the validation boundary).
- **TypeScript is pinned to 6.0.x** although 7.0 resolved first: typescript-eslint 8.74 supports `<6.1` and the TS 7 native compiler ships no JS API for vue-tsc.
- **@tauri-apps/api is pinned to ~2.12** to match the `tauri` crate 2.12.7: `cargo` cannot select tauri 2.13 because a plugin dependency pins `tauri-utils ~2.11`. The Tauri CLI build refuses mismatched minors.
- **shadcn-vue**: the components in `src/components/ui` follow shadcn-vue's structure (reka-ui primitives + cva variants + `cn()`), written by hand rather than through the interactive `shadcn-vue` CLI. Native `<select>` is used for selects (best keyboard/screen-reader support, correct in RTL).

## D-003 QPDF delivery
- QPDF 12.4.2 official `qpdf-12.4.2-msvc64.zip` (SHA-256 `db87077e…2766`, matched against both the GitHub release asset digest and the release's own `qpdf-12.4.2.sha256` file) is bundled under `src-tauri/resources/engines/qpdf/` with its DLLs and license files.
- It is executed from Rust with `std::process::Command` (absolute path, separate arguments, `CREATE_NO_WINDOW`, Windows Job Object), **not** as a Tauri sidecar and **not** through the shell plugin: QPDF needs its DLLs next to it and JavaScript must never be able to launch processes.
- Every invocation passes its arguments through a private `@argfile` inside the job workspace. This keeps passwords off the process command line and avoids length limits on large page assemblies. The argfile is overwritten with zeros and deleted immediately after QPDF exits. Trade-off: passwords exist briefly in a file in the user's app-local-data folder (no forensic-erasure claim).

## D-004 PDFium delivery and thread-safety model
- `pdfium-win-x64.tgz` build chromium/8179 from bblanchon/pdfium-binaries (SHA-256 `836a77c9…41b6`, matched against the release digest) is bundled with all license files.
- Bound dynamically with `pdfium-render 0.9.6` (`pdfium_latest` = 7543 API, `thread_safe`). The newer DLL is ABI-compatible for the functions used; this is verified by the real integration tests.
- **All PDFium work is serialized by one process-wide mutex** (`pdf_engine::pdfium::with`). Concurrent jobs therefore queue on PDFium; QPDF and other engines still run in parallel.
- `PdfPageText::all()` clips text to the unrotated page size and returns nothing for rotated pages; text is extracted from the character stream instead (found by a failing test).

## D-005 Organize operations
- All organize tools are page-assembly plans executed by `qpdf --pages` (merge starts from `--empty`; single-document operations keep the source as primary document so metadata/outlines/forms of that document are preserved). Rotation uses `--rotate=+N:pages`. Blank pages come from a generated blank PDF. Outlines of merged inputs are not combined (QPDF limitation, documented).

## D-006 Generated text (Arabic)
- Text that PDF Studio adds (text-to-PDF, watermarks, page numbers, headers/footers, typed signatures, editor text, form appearances) is laid out with **unicode-bidi** (UAX #9) and shaped with **rustybuzz** (HarfBuzz port) using bundled **Noto Sans** and **Noto Sans Arabic** (OFL). Fonts are embedded as Type0/CIDFontType2 (Identity-H) with a ToUnicode CMap, so text is extractable and searchable. Glyphs are emitted per line with one text matrix and TJ adjustments (per-glyph text matrices broke PDFium's extraction order on rotated pages).
- printpdf 0.13 is used for **images-to-PDF** (required stack). Its text API is not used because overlays must be written into *existing* pages through lopdf and Arabic shaping must be under our control.
- Fonts are embedded whole (no subsetting yet): each used font adds roughly 0.15–0.4 MB (compressed) to outputs. Subsetting is a follow-up.

## D-007 PDF.js data path
- The viewer loads documents through a bounded binary IPC command (`read_granted_file`, raw `ArrayBuffer` response, max 1 GiB) that resolves a read grant in Rust. No custom protocol, no broad asset scope, no Base64. Worker, cMaps, standard fonts, WASM and ICC data are copied from `pdfjs-dist` into `public/pdfjs/` at build time (no CDN).

## D-008 Redaction
- Content-aware removal is not proven safe, so `redact-pdf` uses the specification's permitted **destructive rasterized rebuild**: pages are rendered by PDFium, boxes are burned into pixels, and a new PDF containing only the images is written. Output is verified: no extractable text, no search term in any non-image stream, no Info/Names/Metadata/AcroForm. The UI warns about the loss of text, links, forms and bookmarks.

## D-009 HTML to PDF
- Uses the system **Microsoft Edge** in headless print mode (validated platform adapter; WebView2 ships with Windows). Isolation: an injected CSP (`default-src 'none'`, inline styles and `data:` images/fonts only, `script-src 'none'`), a dead proxy for all traffic including loopback, DNS disabled, throw-away profile, Job Object. Blink scripting cannot be turned off with `--blink-settings=scriptEnabled=false` because headless printing then produces no file; the CSP blocks scripts instead. Verified by a test with a local TCP listener and an inline script (no connection, no script output).

## D-010 Office to PDF
- LibreOffice headless with a fresh per-job user profile (macro security "very high", macro execution disabled, link updates "never"), the document copied into the job workspace (no lock files next to the original), Job Object kill on timeout/cancel. **Network isolation for LibreOffice is not enforced** (documented limitation). The tool is disabled until LibreOffice is installed.

## D-011 OCR
- Tesseract renders nothing itself: PDFium renders pages to PNG at the chosen DPI, Tesseract produces a text-only PDF layer per page (`-c textonly_pdf=1`), QPDF assembles the layers and overlays them on the original pages (`--overlay --to --from`). Pages that already contain text are skipped by default. Disabled until Tesseract with language data is installed.
- **Arabic pages use two recognizers (0.5.0, `ops/ocr_arabic.rs`, `winocr.rs`).** On a real scanned letter Tesseract (tessdata_fast) misread every date and every kashida-stretched word; `Windows.Media.Ocr` (offline, in-process, part of the Windows language pack) read them correctly but confused some letters. The page is cleaned (underlines, long thin strokes), the Windows result is the base and Tesseract words that are confident or agreed by several passes correct its letters. Tesseract never changes a token containing digits. Tokens mixing Latin and Arabic characters are shown as `[?]`. A word is completed from another occurrence in the same document only if an erased stroke crossed it.
- Without the Windows Arabic recognizer the tools fall back to Tesseract alone and warn that numbers may be wrong. Pages that are not mostly Arabic always use Tesseract alone.
- The searchable layer of Arabic pages is written by PDF Studio (invisible text, identity `ToUnicode`) instead of Tesseract.

## D-012 Forms
- `pdfium-render`'s `set_value` only writes `/V` and does not regenerate appearance streams, so filled values would not render reliably (and never for Arabic). AcroForm fields are filled with lopdf, appearance streams are generated with the shaping engine, check boxes/radios switch existing appearance states, `NeedAppearances` is cleared and XFA is removed (reported). Optional flattening uses PDFium.

## D-013 Lossy compression
- No Ghostscript (license gate). "Balanced/Strong/Maximum" recompress simple 8-bit DeviceRGB/DeviceGray images (DCT or Flate) to JPEG with a pixel cap derived from page size and target DPI, only when the result is smaller; images used as soft masks, stencil masks or with Decode arrays are left untouched. Followed by QPDF lossless optimization. Real sizes are reported; a warning is shown when the output is not smaller.

## D-014 Disabled / blocked tools
- `pdf-to-word`, `pdf-to-excel`, `pdf-to-powerpoint`, `edit-original-text` (P2) and `pdf-to-pdfa` (no independent validator) are visible but disabled with reasons from the backend (`tool_availability`). No placeholder execution exists for them.

## D-015 Output safety
- Engines write into a per-job staging folder in app-local-data; verified outputs are moved beside the destination under a temporary name and committed with a **hard link** (atomic no-replace on NTFS), falling back to an existence check on filesystems without hard links. Overwrite happens only when the user confirmed replacement in the native save dialog. Collision policy "rename" adds " (n)". Output paths equal to an input are rejected.

## D-016 Process containment
- External engines run as child processes inside a Windows Job Object with `KILL_ON_JOB_CLOSE` so cancellation/timeouts end the whole process tree. **This is not a sandbox**: engines run with the user's rights and no filesystem or network restriction beyond what is described for HTML.

## D-017 IPC contract
- TypeScript contract types are hand-written (`src/types/contracts.ts`). A three-way snapshot keeps them honest: typed samples (`src/types/contract-samples.ts`, checked by vue-tsc) must equal `tests/contracts/requests.json` (Vitest) and every sample must deserialize into the Rust `JobRequest` (cargo test). `ts-rs` was not adopted to keep the engine crate free of codegen features.

## D-018 Concurrency
- Job concurrency is a semaphore (1–4, default 2) created at start-up; changing it applies after restart.

## D-019 First-party license
- **MIT** (chosen by the owner, 2026-12-24): see `LICENSE`. Third-party components keep their own licenses.

## D-020 Persistence
- SQLite (rusqlite 0.37, bundled SQLite compiled with MSVC), rollback journal (no WAL side files), foreign keys on, versioned migrations in a transaction. History and recent files are **off by default**; no passwords, document content or option JSON are stored.

## Release size profile (2026-11-28)
Release builds use `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true`, with `opt-level = 3` for image codec and deflate crates (per-pixel hot loops). Measured exe: 28.3 MB (default) → 23.7 MB (o3 + LTO) → 18.98 MB (this profile). Heavy PDF work runs in QPDF/PDFium, which are unaffected. `panic` stays `unwind` so job panics become failed jobs. UI fonts reduced from 72 @fontsource files to 9 woff2 subsets (Inter latin/latin-ext, Noto Sans Arabic arabic; weights 400/500/600).

## D-021 Certificate signatures (2026-11-29)
- **Format:** PAdES-style `ETSI.CAdES.detached` with signed attributes contentType, messageDigest (SHA-256) and ESS signingCertificateV2; no signingTime attribute (time is in `/M`). Invisible signature field on page 1. Appended as an **incremental update** (original bytes untouched, cross-reference table or stream matching the original), so earlier signatures remain valid. `/SigFlags 3`. Documents certified with DocMDP P=1 and encrypted documents are refused.
- **Key handling:** the .pfx/.p12 is decrypted by Windows (`PFXImportCertStore` with `PKCS12_NO_PERSIST_KEY | PKCS12_ALWAYS_CNG_KSP`): the key is ephemeral, never written to the user's certificate stores, and only a SHA-256 digest is passed to `NCryptSignHash`. `p12-keystore` was evaluated and rejected because every version pulls a release-candidate `cms` 0.3; Windows' own PKCS#12 implementation also covers legacy 3DES/RC2 files. Signing is therefore Windows-only.
- **CMS:** built with RustCrypto `cms` 0.2.3 / `x509-cert` 0.2.5 / `der` 0.7 (Apache-2.0 OR MIT). Verification uses `ring` 0.17 (Apache-2.0 AND ISC; constant-time, audited code base) for RSA PKCS#1 v1.5 and ECDSA P-256/P-384; signed bytes (signed attributes, TBS certificates) are taken **raw** from the input, never re-encoded.
- **Trust:** Windows root store via `rustls-native-certs` 0.8; chains are built from the CMS certificates, each link's signature and CA flag checked. Validity is evaluated at the *claimed* signing time and reported as claimed, because no timestamp authority is contacted (offline). Revocation is always reported as "not checked". Integrity, identity, validity, timestamp and revocation are separate fields; "valid" requires intact + trusted + valid-at-signing.
- **Self-check:** every produced signature is verified by the same verifier before commit; tests additionally verify every signature with `openssl cms -verify` (OpenSSL 3.5.5 from Git for Windows).
- **Not done:** visible appearance, trusted timestamps (needs a TSA = network), LTV/DSS, certification (DocMDP) signatures, signing with certificates installed in Windows/smart cards, encrypted-input signing, multi-signer CMS, RSASSA-PSS.

## D-022 PDF → Word / Excel / PowerPoint (2026-11-29)
- **No converter engine is bundled.** Reconstruction is deterministic Rust code over PDFium's per-character data (unicode, loose box, size, font, weight/italic, fill colour, render mode, angle), image objects (processed bitmaps) and path objects (thin paths and stroked rectangles become table rules). Coordinates are mapped to display space with the same `PageGeom` used by the editor.
- **Layout:** rows by vertical overlap → segments split at gaps > 1.5 em → words (spaces or gaps > 0.22 em). Right-to-left: characters are ordered by x, glyph clusters (identical boxes) keep PDFium's logical order, RTL words and lines are reversed (visual → logical). Ruled tables from intersecting rules (union-find, ≥ 2 cells); aligned tables from ≥ 3 consecutive rows of short segments that fall into the same column intervals (rejected for prose: > 6 words per segment or median width > 30 % of the page). Reading order by recursive XY-cut (vertical cut first, consecutive bands without columns kept together), mirrored for RTL pages. Paragraphs break on vertical gap, size change, bold change, list markers, short previous line or indentation; alignment, indents, headings (size ≥ 1.25/1.6 × body) and spacing are derived from geometry.
- **Writers:** hand-written OOXML (WordprocessingML, SpreadsheetML with inline strings and plain numeric values — never formulas, PresentationML with master/layout/theme) packaged with the `zip` crate (MIT). DOCX: one paragraph per detected paragraph, `w:bidi`/`w:rtl` for Arabic, tables with `bidiVisual` when RTL, inline pictures, page breaks or section breaks for size changes. XLSX: conservative number recognition (leading zeros, >15 digits, dates and codes stay text). PPTX: page rendered **without its text objects** as the slide background + one editable text box per paragraph; scanned pages stay pictures; image-only mode is a separate, explicitly named option.
- **Honesty rules:** pages without a text layer are never presented as editable text (error when all pages are scans, warning otherwise); OCR-layer text, vector drawings and rotated text are reported per page; every result carries "layout is approximate".
- **Independent verification:** tests read every produced file with LibreOffice (txt/csv/pdf export) and compare with the source text and values. Microsoft Office itself is not installed and has not been used.

## D-023 Arabic extraction in generated PDFs (2026-11-29)
- Noto Sans Arabic draws many letters as a base glyph plus separate dot glyphs (and uses ligatures). A per-glyph ToUnicode CMap cannot describe such clusters, and PDFium invented characters for the unmapped glyphs (found while testing PDF→Word). Every multi-glyph cluster is now wrapped in `/Span <</ActualText …>> BDC … EMC`, the same technique Chromium/Skia use. `tools.rs` now asserts that generated Arabic text extracts intact (previously only the presence of characters was checked). This affects text → PDF, watermarks, headers/footers, page numbers, visual signatures, editor text and form appearances.

## D-024 PDF/A-2b without Ghostscript (2026-11-29)
- **Validator first:** veraPDF (GPLv3+/MPLv2, Java) is an *optional external engine*, like Tesseract and LibreOffice — not bundled. It was installed on the development machine user-level (Temurin 21 JRE zip verified against Adoptium's SHA-256; veraPDF 1.30.4 installer verified with the published GPG key 13DD 102B … 78B1 7FE7; unattended CLI-only install). The app discovers `%LOCALAPPDATA%\Programs\veraPDF` / `Program Files\veraPDF` and a Java runtime (JAVA_HOME, Temurin, Adoptium, Java, Microsoft JDK folders) and calls `java … org.verapdf.apps.GreenfieldCliWrapper --flavour 2b --format json` directly — never through `cmd.exe`. Without veraPDF the tool is disabled with a reason.
- **Converter:** QPDF normalization (`--decrypt --decode-level=generalized --compress-streams=y --force-version=1.7`), lopdf fix-ups (XMP pdfaid part 2/B with Info-consistent title/author/subject/keywords/creator/producer and canonical UTC dates; sRGB output intent with an ICC v2 profile **generated in code** from the sRGB parameters; JavaScript, forbidden actions and named actions removed; Sound/Movie/Screen/3D/RichMedia/FileAttachment annotations and annotations without appearance removed, empty appearances for appearance-less widgets, annotation flags fixed, D/R appearances dropped; embedded files, XFA, NeedAppearances removed; TR/TR2 transfer functions; image Interpolate/Alternates/OPI; optional-content configuration Name/AS), embedding of non-embedded standard fonts from `%WINDIR%\Fonts` (Arial/Times New Roman/Courier New are metric-compatible with Helvetica/Times/Courier; widths recomputed from the embedded program; restricted-licence fonts are not embedded), final QPDF rewrite with `--newline-before-endstream` (6.1.7.1).
- **Delivery rule:** the file is written only when veraPDF reports it compliant; otherwise the job fails, nothing is saved and the first failed rules (clause-test + veraPDF message) are shown. Ghostscript stays license-gated and is not used.

## D-025 Editing original text (2026-11-29)
- **In place, never covered:** the page content stream is decoded strictly with lopdf (a lossless decode/encode round trip is required, otherwise the page is read-only) and interpreted (q/Q/cm, BT/ET, Tf Tc Tw Tz TL Ts Tr, Td TD Tm T*, Tj TJ ' ", BMC/BDC/EMC). Consecutive text-showing operators in one text object, font and size on one baseline form a *run*. An edit rewrites the first operator of the run and empties the others; unreferenced objects are pruned so the old content stream does not survive in the file.
- **Fonts:** text is decoded through ToUnicode, the font encoding and /Differences glyph names. The original font is kept when every new character can be encoded and — for embedded (subset) fonts — the code is already used with that font in the document (so the glyph exists). Otherwise, and always for Arabic/complex scripts, the run is shaped with rustybuzz and drawn with the embedded Noto fonts (unique resource names, Tc/Tw/Tz/Ts reset and restored, ActualText for multi-glyph clusters); RTL replacements keep the original right edge.
- **Marked content:** /ActualText spans give the run text; /ReversedChars sequences are read in reverse. When a run is edited, ActualText/ReversedChars wrappers that only cover that run are removed (readers would otherwise apply them to the new glyphs).
- **Verification:** after saving, PDFium must extract the new text (exact, or every character for complex scripts) and the old text must occur fewer times on that page than before; otherwise nothing is delivered.
- **Not editable:** Type 3 fonts, CID fonts without Identity-H or ToUnicode, invisible (OCR) text, text inside form XObjects, multi-line paragraph reflow.

## D-026 Installing optional engines from the app (2026-11-29)
- **Requested by the owner:** most users do not have Tesseract, LibreOffice or veraPDF. The Engines page gets an Install button per engine; nothing is downloaded until the user confirms a dialog listing files, hosts, sizes, licenses and the target folder.
- **Pinned, not "latest":** each artifact is a fixed HTTPS URL with exact size and SHA-256 compiled into the app (Temurin `.sha256.txt`, LibreOffice `.sha256`, winget manifest for Tesseract, GPG-verified veraPDF release, tessdata_fast at a fixed commit). Updating an engine version means updating the pins and re-testing.
- **No new network stack:** downloads use Windows' `curl.exe` from the system directory (Schannel TLS) through the existing controlled-process runner (Job Object, cancel, timeout), with HTTPS-only redirects and `--max-filesize`.
- **Per-user, no system changes:** everything goes under `%LOCALAPPDATA%\Programs` (already searched by discovery). LibreOffice uses an administrative MSI unpack instead of a machine install; Java and veraPDF need no installer service; only the Tesseract NSIS installer may ask for elevation (its manifest requests it), so it is started through the Windows shell and the user sees the normal UAC prompt.
- **Not overwriting, removable:** an existing non-empty target folder stops the install; created folders get a marker file and only marked folders can be removed (Tesseract through its own uninstaller).
- **Existing Tesseract protected:** the UB Mannheim installer silently runs the uninstaller of any registered Tesseract before installing (found while testing). PDF Studio therefore refuses the Tesseract install when Windows has one registered (HKLM/HKCU `Software\Tesseract-OCR` or its uninstall key) and points to *Choose program…* instead.
- **Licenses:** engines stay separate programs downloaded from their vendors (GPL/MPL/Apache); PDF Studio redistributes none of them. Ghostscript stays disabled (AGPL review).

## D-027 Signed updates (0.6.0)
- **Tauri updater with the project's own signing key**, manifest `latest.json` on GitHub releases, `requireSignedVersion` on (an old signed installer cannot be passed off as a newer version). Uses Windows' TLS (`native-tls`), called from Rust only: the webview gets no updater permission.
- **Consent first** (master plan, section on updates): the app asks once; until the answer it contacts nothing. No forced updates; every failure leaves the current version usable.

## D-028 0.7.0: signatures online only on request, redaction text layer, manual tables
- **Network stays opt-in.** Timestamps (RFC 3161, `CryptRetrieveTimeStamp`) and revocation (`CertVerifyRevocation`) are the only new network uses, each off by default and chosen per job. A timestamp request contains a hash of the signature value, not the document. A revocation request tells the certificate's issuer (or its CRL host) that this certificate is being checked.
- **Revocation is reported as unavailable, never as good, when no answer arrives.** It is asked only for certificates whose chain is already trusted. Revoked means the identity is not verified, whatever the integrity says.
- **A trusted timestamp decides the validity date**; otherwise the signing time stays the signer's claim.
- **Redaction still rasterizes.** The original text objects never reach the output. With "keep text" a new invisible layer is written from words that touch no redaction box and are visible in the rendered picture; the result is re-read and rejected when a redacted term is found.
- **Manual tables instead of more guessing:** column detection on arbitrary PDFs cannot be made reliable, so the user can correct it on the page.
- **Font subsetting keeps glyph ids** (unused outlines are emptied), so shaping results and ToUnicode maps stay valid.
- **Handwriting is not offered.** Neither Tesseract nor Windows OCR reads Arabic handwriting reliably; unreadable words remain `[?]`.

## D-029 Automatic tests on GitHub
- Four jobs on `windows-latest`: screens, Rust engine tests, installer build, and an install/start/uninstall check on a **second, separate runner** that has no build tools output from the first (`scripts/check-installer.ps1`). Runners have WebView2 and developer software preinstalled, so this is not proof for a bare Windows installation.
- Actions are pinned by commit, the token is read-only, no secret is available: the updater key stays on the owner's computer and releases are still made there.
- LibreOffice, Tesseract and veraPDF are not installed on the runners; the tests that need them are listed as not run in the job summary.

## D-030 Image to text: several file types (0.7.1)
- The recognized words and their positions become a page for the layout analysis of PDF → Word, so the existing Word and Excel writers are reused. Table borders are found as long thin dark lines in the picture.
- Lines stay separate when the next word would still have fitted (letterheads, lists); otherwise they flow into one paragraph.
- Logos, stamps and signatures are not copied into Word; the PDF type keeps the whole picture.
- Numbers still come only from the Windows recognizer. Its half-size pass may complete a number when it read the same digits plus more over a wider, otherwise empty place (the lost final ٠).
