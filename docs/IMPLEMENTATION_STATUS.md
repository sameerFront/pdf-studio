# Implementation status

Last updated: 2026-11-28. States: `not-started`, `in-progress`, `implemented` (real code, not fully verified), `verified` (real engine tests with independent output checks pass), `blocked` (concrete blocker recorded).

## Environment (actual)
Windows 11 Home 10.0.26300 x64 · Rust 1.99.1 MSVC (directory override) · MSVC 14.44.35207 · Windows SDK 10.0.26100 · Bun 1.4.5 · Node 24.14.0 · WebView2 158.0.4370.45 · QPDF 12.4.2 (bundled) · PDFium chromium/8179 (bundled) · Microsoft Edge 158 (system) · Tesseract 5.4.0.20240606 (winget UB-Mannheim.TesseractOCR; eng + osd, plus ara.traineddata from tesseract-ocr/tessdata_fast, git blob c8d129c6…) · LibreOffice 26.8.3.1 (winget).

## Milestones
| Milestone | State | Notes |
|---|---|---|
| M0 Environment & spikes | verified | toolchain installed with user approval; QPDF + PDFium pinned and hash-verified; merge spike proven |
| M1 Vertical slice & foundation | verified | shell, routing, themes, en/ar + RTL, registry, grants, dialogs + native drop, staging/no-clobber commit, typed IPC, job manager, SQLite; merge verified in unit, integration, native pipeline, mocked UI and **real desktop** tests |
| M2 Viewer & page organization | verified (organize) / implemented (viewer) | all organize tools verified; viewer (PDF.js tabs, thumbnails, outline, search, zoom, rotate view, print, save copy, password prompt, safe links) implemented, exercised only through build/type checks and manual-free E2E boot — no automated viewer rendering test |
| M3 Core conversion, optimization & security | verified | PDF↔images, PDF→text, extract images, text/images→PDF, compression, protect/unlock/permissions, metadata |
| M4 Basic editing | verified (engine) / implemented (editor UI) | overlays, watermark, page numbers, crop, header/footer, visual signature, forms verified at engine level; interactive editor UI implemented, not covered by automated UI tests |
| M5 Optional engines | verified | HTML (Edge), OCR (Tesseract, English + Arabic), Office→PDF (LibreOffice: RTF/DOCX/XLSX), repair, redaction, comparison verified; advanced compression without Ghostscript; PDF/A-2b verified with veraPDF |
| M6 Difficult tools (P2) | verified (controlled fixtures) | certificate signing + signature verification **verified** (real crypto, independent OpenSSL check, desktop E2E); PDF→Word/Excel/PowerPoint **verified on controlled fixtures** (LibreOffice read-back, desktop E2E for Word); original-text editing **verified on controlled fixtures** |
| M7 Release hardening | partial | NSIS/MSI built, installed, launched, uninstalled on this machine; security notes, notices, docs done; no code signing; no clean-VM test; no performance benchmark suite |

## Tools
| Tool ID | Priority | State | Engine | Evidence (tests) | Remaining / blocker |
|---|---|---|---|---|---|
| merge-pdf | P0 | verified | QPDF | `organize::merge_*` (order B1,A1,A2, source SHA-256 unchanged, Unicode/leading-hyphen paths, invalid range, non-PDF), `pipeline_tests::merge_through_full_pipeline…`, desktop E2E step 2 | outlines of inputs not merged |
| split-pdf | P0 | verified | QPDF | `split_five_pages_by_two_yields_2_2_1`, pipeline split test, desktop E2E step 3 | — |
| organize-pdf | P0 | verified (engine) | QPDF | `organize_mixed_sequence` (order, blank, rotations) | organizer UI not UI-tested |
| remove-pages | P0 | verified | QPDF | `remove_extract_reverse_duplicate`, pipeline failure test (empty result rejected) | — |
| extract-pages | P0 | verified | QPDF | same | — |
| rotate-pdf | P0 | verified | QPDF | `rotate_selected_pages_only` (+ PDFium display size) | — |
| duplicate-pages | P0 | verified | QPDF | `remove_extract_reverse_duplicate` | — |
| reverse-pages | P0 | verified | QPDF | same (all + contiguous range, non-contiguous rejected) | — |
| insert-pages | P0 | verified | QPDF | `insert_blank_and_document_pages` (Letter size verified) | — |
| word-to-pdf / excel-to-pdf / powerpoint-to-pdf | P1 | verified (Word, Excel) / implemented (PowerPoint) | LibreOffice 26.8.3.1 | `optional_engines::office_documents_convert_with_libreoffice` (RTF, 2-page DOCX with Arabic, XLSX cell values incl. formula result, unsupported extension rejected, no lock files); desktop E2E Word→PDF through the UI | no PPTX fixture yet; LibreOffice network isolation not enforced |
| images-to-pdf | P0 | verified | printpdf + image | orientation, order, alpha→white, quadrant colours, bad input | multi-frame TIFF rejected (by design) |
| html-to-pdf | P1 | verified | Edge headless | `html_to_pdf_is_offline_and_script_free` (no listener contact, no script output, A4) | Edge is a system dependency |
| text-to-pdf | P0 | verified | lopdf + rustybuzz | multipage English, line order, Arabic glyphs extractable, invalid UTF-8 rejected | font subsetting |
| pdf-to-images | P0 | verified | PDFium + image | PNG/JPG/WEBP/TIFF, dimensions at DPI, transparency rules | WEBP is lossless only |
| pdf-to-text | P0 | verified | PDFium | exact text with separators, OCR hint for image pages | — |
| extract-images | P0 | verified | lopdf | pixel-identical extraction | JBIG2/CCITT/16-bit skipped with warning |
| pdf-to-word | P2 | verified (controlled fixtures) | PDFium 8179 + own layout analysis + OOXML writer | `reconstruct.rs`: Edge-made report (heading, 2 wrapped paragraphs, ruled table, picture, 2-column text, Arabic) → DOCX read back by LibreOffice in order; Arabic text→PDF round trip; desktop E2E | approximate layout; vector drawings not converted; scans need OCR first |
| pdf-to-excel | P2 | verified (controlled fixtures) | same | ruled table → typed cells (1250, −40, 12.5 %) read back by LibreOffice CSV; text mode; no-table PDF refused | merged cells and multi-line rows not reconstructed; no manual column correction UI |
| pdf-to-powerpoint | P2 | verified (controlled fixtures) | same + PDFium background render | slide per page, editable text boxes over a text-free background, read back by LibreOffice Impress; explicit image-only mode | shapes/charts stay in the background picture; scanned pages kept as pictures |
| compress-pdf | P0/P1 | verified | QPDF + image | lossless verified + text retained; lossy recompresses and shrinks | no Ghostscript; no visual-similarity metric yet |
| repair-pdf | P1 | verified | QPDF | broken xref recovered, truncated fails clearly | — |
| flatten-pdf | P1 | verified | PDFium | annotations 0 after flatten, appearance retained | — |
| pdf-to-pdfa | P1 | verified (controlled fixtures) | QPDF + lopdf fix-ups + **veraPDF 1.30.4** (independent validator, optional engine, Java 21) | `pdfa.rs`: lopdf (non-embedded Helvetica), Arabic text→PDF, images→PDF, encrypted input, Edge HTML, LibreOffice RTF all pass veraPDF PDF/A-2b and are re-validated; JavaScript/Launch/Movie/appearance-less annotations removed; CMYK document refused with rule 6.2.4.3 and nothing saved; desktop E2E | PDF/A-2b only; DeviceCMYK, non-embedded CID fonts, custom-encoded non-embedded fonts and broken embedded fonts are refused (reported by veraPDF); whole system fonts are embedded (no subsetting) |
| edit-pdf | P0/P1 | verified (engine) | lopdf overlays | text/shape/ink/image/highlight/note persist; render check | editor UI not UI-tested; no resize handles (move only) |
| watermark-pdf | P0 | verified | lopdf | selected pages only, Arabic text | — |
| page-numbers | P0 | verified | lopdf | "Page n of 5" on mixed/rotated pages | — |
| crop-pdf | P0 | verified (engine) | lopdf | CropBox geometry via PDFium | crop UI not UI-tested |
| header-footer | P1 | verified | lopdf | {page}/{total}/{date}/{file} substitution | — |
| edit-metadata | P0 | verified | lopdf | Arabic title, removed author, original unchanged | XMP removed (reported) instead of rewritten |
| sign-pdf (visual) | P1 | verified (engine) | lopdf | typed signature extractable; image path tested via edit items | signature UI not UI-tested |
| redact-pdf | P1 | verified | PDFium rasterize | canary absent from bytes, streams and text; black box rendered | text-preserving redaction not implemented |
| compare-pdf | P1 | verified (engine) | PDFium | inserted/deleted/changed identified; LCS alignment unit test | compare UI not UI-tested |
| fill-pdf-form | P1 | verified | lopdf + PDFium | text (Arabic), checkbox, radio filled and rendered; flatten removes widgets; bad values rejected | XFA unsupported (reported) |
| edit-original-text | P2 | verified (controlled fixtures) | own content-stream interpreter (lopdf) + PDFium check + Noto fallback | `textedit.rs`: non-embedded Helvetica edited in the original font (old text absent from the whole file, incl. orphaned streams); Chromium subset fonts: letters in the subset keep the font, new letters and Arabic switch to embedded Noto (ActualText/ReversedChars spans of the old glyphs removed, right edge kept for RTL), re-editable; PDF Studio text→PDF edited in its font; invisible OCR text and stale edits refused; rendering checked visually; desktop E2E | single-line runs only; Type 3, non-Identity CID encodings, CIDs without ToUnicode, text in form XObjects and unparseable pages not editable; longer text may overlap (warned); signatures invalidated |
| protect-pdf | P0 | verified | QPDF | AES-256 (AESv3) confirmed, wrong/missing password rejected by PDFium, desktop E2E step 4 | — |
| unlock-pdf | P0 | verified | QPDF | missing/wrong password fail; output unencrypted with same text | — |
| pdf-permissions | P0 | verified | QPDF | permission flags confirmed with `--show-encryption` | advisory only (documented) |
| remove-metadata | P0 | verified | lopdf + QPDF | canary metadata absent from bytes; exclusions reported | — |
| digital-signature | P2 | verified | Windows CNG (key op) + RustCrypto `cms` 0.2 / `x509-cert` 0.2 | `signatures.rs` (RSA, ECDSA P-256, AES and 3DES PKCS#12, xref-stream input, second signature; every signature verified by `openssl cms -verify`), native pipeline test, desktop E2E | invisible signature only; no timestamp (offline); encrypted PDFs must be unlocked first |
| verify-signature | P2 | verified | `ring` 0.17 + `cms` 0.2 + Windows root store (`rustls-native-certs`) | `signatures.rs`: intact / modified / bad signature / untrusted / trusted / expired-at-signing / expired-now / key usage / appended changes; desktop E2E | revocation never checked (offline); timestamps and DocTimeStamps not validated; single-signer CMS only |
| ocr-pdf | P1 | verified | Windows OCR (Arabic) + Tesseract 5.4 + QPDF overlay | `optional_engines::ocr_pdf_makes_scan_searchable_and_skips_text_pages` (EN word recall 1.00, text page untouched, appearance unchanged); Arabic searchable layer in `arabic_ocr_and_scanned_pdf_to_text` | PDFium may extract the lines of an Arabic OCR layer in reverse order |
| image-to-text | P1 | verified | Windows OCR (Arabic) + Tesseract 5.4 | `image_to_text_with_exif_handling` (word recall 1.00), `arabic_dates_are_exact_with_the_windows_recognizer`, one real scanned Arabic letter (manual check) | handwriting, stamps and text under signatures are not reliable |
| scanned-pdf-to-text | P1 | verified | Tesseract 5.4 | `arabic_ocr_and_scanned_pdf_to_text` (page order, EN and AR word recall 1.00, unknown language rejected) | — |

## Cross-cutting
| Area | State | Evidence |
|---|---|---|
| File grants / path safety | verified | `grants.rs` tests, pipeline alias/changed-file/wrong-kind tests |
| No-clobber commit, collision rename, cleanup | verified | `commit.rs` tests, pipeline tests |
| Cancellation | verified (queued/before-run) | pipeline cancel test, engine cancel test; cancellation during a long QPDF run not automated |
| Passwords never stored | verified | retry snapshot test, `Secret` debug redaction test |
| Settings/history/favorites (SQLite) | verified | `storage.rs` tests, desktop E2E (language persisted) |
| English/Arabic + RTL | verified | locale parity tests, Vitest RTL, Playwright, desktop E2E screenshot `docs/screenshots/home-ar.png` |
| Themes | verified | Playwright dark-theme token test |
| Engine installation (Install/Remove buttons) | verified for veraPDF+Java and LibreOffice (real installs into a temp folder); Tesseract: refusal when already registered verified, full install untested (see TEST_REPORT) | `install.rs` unit tests, `tests/install.rs` real installs into a temporary folder, Playwright engines flow |
| Signed updates | verified on this machine (see TEST_REPORT) | `updates.rs` tests, Playwright consent flow, real update of an installed test build |
| Installer | verified on this machine | NSIS silent install/launch/uninstall twice (see TEST_REPORT) |

## Next steps (exact)
1. Add a PPTX fixture for powerpoint-to-pdf and a mixed Arabic/English OCR page; consider network isolation for LibreOffice.
2. Add automated UI tests for viewer rendering, organizer drag/keyboard, editor interactions, crop/sign/redact/compare screens (desktop WebDriver harness in `tests/desktop/run.mjs`).
3. Font subsetting for generated text; resize handles in the editor; outline merging on merge.
4. All planned tools are implemented; widen real-world fixture coverage (corpus of producer PDFs) for P2 tools (with veraPDF; installation approved by the owner) are next; see DECISIONS D-014 and D-021.
5. Set up CI and code signing.
