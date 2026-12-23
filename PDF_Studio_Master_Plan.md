# PDF Studio — Master Development Plan & Claude Code Execution Specification

**Status:** Build specification / not an implemented application  
**Target:** Windows 10/11 x64 first; portable architecture for Linux and macOS  
**Product name:** PDF Studio (working name; verify availability before publishing)  
**Product model:** Free, open-source, local-first desktop PDF toolkit  
**Scope reference:** iLovePDF and PDF24 Creator; original design, code and branding  
**Language of specification:** English (application UI: English and Arabic)

---

## 0. MASTER PROMPT FOR CLAUDE CODE

> Copy the entire following instruction into Claude Code, with this Markdown file in the root of the project. All later sections are normative requirements.

You are the lead software architect, senior Rust/Tauri engineer, senior Vue/TypeScript engineer, security engineer, UI/UX designer and QA automation engineer responsible for building PDF Studio. Read this entire file before making changes. Implement the actual application in the current repository, not a tutorial, mockup, or another proposal. This document is the source of truth for feature scope, technical architecture, acceptance criteria and release gates.

Your mission is to deliver an original, production-quality, offline desktop application inspired by the functionality of iLovePDF and PDF24. Use Rust, Tauri 2, Vue 3 Composition API with `<script setup lang="ts">`, TypeScript, Vite, Tailwind CSS 4, shadcn-vue, Pinia, SQLite and Bun. Do not substitute Electron, Python, a remote API, Laravel, React, or a browser-only application. Native engines and the few narrowly scoped additional libraries specified below are permitted. Keep all document processing local.

### Execution instructions

1. Inspect the current repository, existing changes, operating system, available compilers, package managers and engines. If the repository is empty, initialize it; otherwise preserve unrelated work and integrate carefully. Do not overwrite user files or reset Git history.
2. Create `docs/IMPLEMENTATION_STATUS.md` with all tool IDs, milestones, states (`not-started`, `in-progress`, `implemented`, `verified`, `blocked`), evidence and remaining work. Create `docs/DECISIONS.md` and `docs/TEST_REPORT.md`. Record the actual environment and versions.
3. Establish compatible stable dependency versions from their official documentation; commit `bun.lock` and `Cargo.lock`. Do not invent versions or APIs. Use upstream documentation when uncertain. Keep changes modular and reviewable.
4. Work through the milestones in this file in order. Start with one real vertical slice: selecting PDFs in the UI, merging via Rust/QPDF, validating the output, saving it, opening it and testing it. Then expand until every in-scope feature has been implemented or has a concrete, documented blocker. Do not stop at scaffolding, a dashboard, or an MVP if additional in-scope work is feasible in the current session.
5. For each feature implement the real engine operation, Rust validation, typed IPC contract, Vue UI, error handling, cancellation where applicable, output verification and tests. The frontend must not simulate completed processing. Keep unfinished or unavailable tools visibly disabled with a reason. Never return a dummy file or silently substitute a different output format.
6. Run relevant tests after every milestone. Inspect actual errors, correct root causes, and rerun tests. Use generated, deterministic fixtures with known expected results. Test real engine binaries, actual output files and a real desktop runtime where the environment supports it. A mocked IPC test is not proof of native integration.
7. Continue independently through all feasible milestones. Ask only when blocked by an irreversible operation, missing permission, signing credential, licensing decision or essential information that cannot safely be assumed. Never disable protections or hide failures to make builds pass. Do not install system-wide software, publish releases, push commits, expose credentials, or change unrelated system settings without permission. Project-local setup using verified dependencies is preferred.
8. If session/context limits or environmental constraints prevent completing everything, preserve the working repository, update the status and test report with exact next commands and unfinished tasks, and stop truthfully. Do not claim background work or completion without evidence. Resume using these files in a later session if needed.
9. Before finishing, run the complete quality gate, build the release application/installer if possible, and document exact commands, exit statuses, passed/failed/skipped counts, platform limitations, artifacts, licenses, known bugs and unsupported cases. Never claim a Windows installer was tested if running on another OS without a real Windows test environment.
10. Keep AI features, automation workflows, watched folders, plugin marketplace, cloud synchronization, advanced document management and mobile companion apps out of scope. Do not add them unless explicitly requested later.

**Definition of completion:** A usable desktop application with real local tools; reliable data handling; the specified Arabic/English UX; passing tests for all advertised functionality; reproducible development and packaging instructions; and transparent reports for any features that remain blocked. No fake progress, fake test results, fake release artifacts, placeholder buttons or unexplained TODOs in shipped functionality.

---

# 1. Product Requirements

## 1.1 Product principles

- No account, subscription, paywall, advertisements, tracking or mandatory network access.
- All file operations run locally. Optional dependency acquisition and signed update checks may use the internet only with clear user consent; never transmit documents, file names, passwords or document contents.
- Windows-first, x64. Linux and macOS are future platform targets, not release claims until separately built and tested.
- Original branding and interface; do not copy competitor source code, icons, logos or proprietary assets.
- Preserve original input files by default; generate verified output files in user-selected locations.
- No arbitrary file size or count limits for commercial reasons. Enforce configurable technical resource limits to prevent memory exhaustion, oversized images, disk exhaustion and denial of service.
- English and Arabic translations, full RTL and LTR, light/dark/system themes.
- Fully functional keyboard navigation, screen-reader labels, visible focus and usable high-DPI layout.
- Open-source release with reproducible dependency inventory and license notices.

## 1.2 Scope and priority

- **P0 — core:** app shell, file selection, viewer, page organization, image conversion, text extraction, lossless optimization, protection, basic editing, settings, job execution, history and packaging.
- **P1 — expanded standard toolkit:** Office-to-PDF, advanced compression, OCR, HTML conversion, visual signing, forms, repair, comparison, PDF/A and permanent redaction (subject to feature-specific safety and license gates).
- **P2 — difficult standard tools:** editable PDF-to-Office reconstruction, limited original-text editing and certificate-based digital signatures. These are part of the overall product plan, but cannot be represented as complete until real acceptance tests pass. Do not present P2 as guaranteed parity with a proprietary converter.
- **Excluded:** local/remote AI, chat with PDF, visual workflows, smart folders, plugins, cloud, auto-classification, cross-device sharing, virtual printer drivers and scanner hardware integration. No feature creep.

A release may ship only the features verified on that platform. A core release is not equivalent to the completed overall product scope.

# 2. Required Tech Stack

| Layer | Required technology | Responsibilities |
|---|---|---|
| Desktop | Tauri 2 | Native window, lifecycle, IPC, capability controls, installer |
| Backend | Rust (stable) | Validation, file handling, engine adapters, processing, job scheduler |
| Frontend | Vue 3 + TypeScript | Composition API, typed UI, `<script setup lang="ts">` |
| Build | Vite | Local bundle and development server |
| Styling | Tailwind CSS 4 + shadcn-vue | Design tokens, accessible UI primitives |
| State | Pinia | Transient UI state and backend projections |
| Persistence | SQLite via rusqlite (bundled where compatible) | Settings, history, recent files, favorites, engine metadata |
| Package manager | Bun | Frontend installs and scripts, committed lockfile |
| Routing | Vue Router | Local feature routes |
| Localization | Vue I18n | English/Arabic, RTL |
| Icons | lucide-vue-next | Consistent iconography |
| Toasts | vue-sonner | Nonblocking operation notifications |
| Viewer | PDF.js / pdfjs-dist | Local viewer, text layer, search, zoom, print |
| Input validation | Zod, vee-validate where useful | Typed frontend validation; not a security boundary |
| Drag/drop | SortableJS or compatible Vue 3 wrapper | Reorder selected files and pages |
| Tests | Vitest, Vue Test Utils, Playwright, Cargo test, desktop WebDriver | See QA section |

### 2.1 Rust dependencies

Use only what each crate requires: `serde`, `serde_json`, `tokio`, `tokio-util` (cancellation), `rayon` where beneficial, `rusqlite`, `lopdf`, `pdfium-render`, `printpdf`, `image`, `uuid`, `chrono` or `time`, `thiserror`, `anyhow` for internal context, `tracing`, `tracing-subscriber`, `tempfile`, `sha2`, `zeroize` where useful. Use bounded async channels and semaphores. Consider a reviewed Rust font shaping/bidi stack (e.g. rustybuzz plus Unicode bidi support) for Arabic overlays; a font alone is insufficient. Add OOXML writers and validators only when implementing P2 features, after evaluating licenses and API maturity. Document any new dependency in `docs/DECISIONS.md`.

### 2.2 Tauri integrations

Use dialog, opener, window-state, single-instance, and optional updater/process/notification plugins as needed. Use shell/filesystem plugins only if necessary and with narrow scopes; prefer Rust-side native execution and file I/O. Never expose unrestricted shell execution, arbitrary process launch or broad filesystem permissions to JavaScript. Configure capabilities by window and purpose. Do not grant a capability merely because a plugin is installed.

### 2.3 Native engines and ownership

| Engine | Role | Delivery |
|---|---|---|
| QPDF | Structural transformations, page selection, AES encryption, structural optimization/check/repair | Core; pinned binary/adapter |
| lopdf | Targeted PDF object and metadata manipulation | Core Rust crate |
| PDFium + pdfium-render | Native rendering, page geometry, text positions/extraction, thumbnails | Core; matching pinned native library |
| PDF.js | Interactive viewer; not the mutation backend | Core, all assets bundled |
| printpdf + image | Generate new PDFs, image pages, overlay assets | Core |
| LibreOffice headless | Office formats to PDF | Optional installed or redistribution-reviewed full bundle |
| Tesseract + traineddata | OCR, text extraction/searchable layers | Optional offline package; eng + ara, osd if used |
| Ghostscript | Optional advanced lossy PDF optimization/PDF-A conversion where supported | License gate; do not bundle or enable distributed integration before review |
| Local HTML print renderer | HTML-to-PDF using a validated platform adapter | Optional; block remote resource loading |
| veraPDF | Independent PDF/A conformance validation | Optional, review redistribution/runtime requirements |

QPDF is not a rendering or text-reconstruction engine. LibreOffice does not guarantee PDF-to-editable-Office fidelity. Tesseract consumes images, not input PDF directly. PDFium is not inherently safe for unrestricted parallel calls: follow binding and native-library thread-safety requirements, use serialized access or isolated workers. Keep adapters replaceable. Never download unsigned/unverified native binaries from arbitrary URLs.

# 3. Architecture

```mermaid
flowchart TD
  UI[Vue 3 + TypeScript + Pinia] --> IPC[Tauri typed commands and channels]
  IPC --> APP[Rust application services and authorization]
  APP --> JOB[Bounded job scheduler]
  APP --> STORE[SQLite repositories]
  APP --> FILE[File grants and temporary workspaces]
  JOB --> CORE[PDF core and operation modules]
  CORE --> Q[QPDF / lopdf]
  CORE --> P[PDFium / image / printpdf]
  CORE --> O[LibreOffice / Tesseract / optional engines]
  CORE --> VALIDATE[Independent output validation]
  VALIDATE --> OUT[User-approved output path]
  UI --> VIEW[Local PDF.js viewer]
  FILE --> VIEW
```

### 3.1 Layering and invariants

- Vue owns presentation; Rust owns durable state, engine calls and permissions. No server in production. Vite dev server only during development.
- Shared typed contracts with Serde `camelCase`; generate TypeScript types from Rust or validate contract snapshots in CI. Avoid `any` and ambiguous page numbers.
- Public page ranges are 1-based inclusive; convert once to engine-specific indices. Keep normalized selections and ordering explicit.
- File grants: a trusted Rust-side chooser or native drop handler grants access and returns opaque IDs with safe display metadata. Rust resolves IDs; do not accept arbitrary paths from untrusted webview commands. Output grants are separate from read grants. On restart, reopen saved paths only with explicit trusted user action or documented persisted authorization.
- Job requests use a tagged union per tool. Reject unknown fields where appropriate and validate all options and file grants again in Rust. No generic command that accepts an executable or arbitrary argument array.
- No large PDF byte arrays or Base64 in Pinia or routine IPC. For PDF.js use a scoped local protocol or bounded binary transfer with verified grants/range handling; never expose the entire filesystem. Bundle worker, fonts, CMaps and WASM resources as needed; no CDN.
- Separate CPU-bound work from async UI commands. Native parsers should run in isolated worker processes when feasible, especially for hostile input; a subprocess is not itself a sandbox. Document and test actual containment mechanisms.
- Output staging in destination directory when possible; validate then commit safely with no-clobber/explicit overwrite semantics. For multi-output operations, report each committed file and clean up uncommitted staging. Do not claim whole-batch atomicity across volumes.

### 3.2 Repository layout

```text
pdf-studio/
├── src/
│   ├── app/                 # bootstrap, layouts, routes
│   ├── assets/              # local fonts, styles, icons
│   ├── components/{ui,common,files,tools,viewer}/
│   ├── features/{home,organize,convert,optimize,edit,security,ocr,viewer,history,settings}/
│   ├── composables/
│   ├── stores/
│   ├── services/            # typed Tauri gateway
│   ├── types/               # generated/shared contracts
│   ├── schemas/
│   ├── locales/{en.json,ar.json}
│   ├── App.vue
│   └── main.ts
├── src-tauri/
│   ├── src/{commands,state,security}/
│   ├── src/{lib.rs,main.rs}
│   ├── capabilities/
│   ├── binaries/
│   ├── resources/
│   ├── icons/
│   ├── Cargo.toml
│   └── tauri.conf.json
├── crates/
│   ├── pdf-core/            # DTOs, errors, page geometry, shared interfaces
│   ├── pdf-operations/      # organize, edit, convert, optimize, security, OCR modules
│   ├── engine-manager/      # adapters, manifest, process runner
│   ├── job-manager/         # queue, cancellation, lifecycle
│   ├── file-manager/        # grants, workspaces, output commits
│   └── app-storage/         # SQLite migrations and repositories
├── scripts/                 # setup, engine verification, tests, packaging
├── tests/{fixtures,integration,e2e,performance}/
├── docs/{ARCHITECTURE,DECISIONS,IMPLEMENTATION_STATUS,TEST_REPORT,SECURITY,ENGINES,RELEASE}.md
├── .github/workflows/
├── Cargo.toml               # Cargo workspace including src-tauri
├── Cargo.lock
├── package.json
├── bun.lock
├── vite.config.ts
├── tsconfig.json
├── README.md
├── CONTRIBUTING.md
├── SECURITY.md
├── CHANGELOG.md
├── THIRD_PARTY_NOTICES.md
└── LICENSE                 # after license decision
```

Prefer modules within a crate until separation provides real value. Avoid dozens of empty abstraction layers. Each feature has a route, options schema, typed service, feature components and tests.

# 4. Complete Feature Catalog & Acceptance Criteria

Tool IDs are stable identifiers for registry, tests and history. Priority is delivery order, not a promise that hard features already work. Each row requires real UI + real local execution + tested output. For each applicable tool include input validation, error state, output location, cancel, progress and open-result actions.

## 4.1 Organize PDF

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| merge-pdf | P0 | Merge multiple documents; drag order; optional ranges per input | A=[A1,A2], B=[B1]; order B,A produces B1,A1,A2; sources unchanged |
| split-pdf | P0 | Separate every page, fixed intervals, custom ranges; one or many outputs | 5 pages split by 2 yields 2,2,1; invalid ranges rejected |
| organize-pdf | P0 | Thumbnail grid, reorder, delete, rotate, duplicate, insert, multiselect | Save a mixed sequence and verify visible labels/order/rotations |
| remove-pages | P0 | Remove selected pages/ranges | Keep correct remaining pages; reject empty document |
| extract-pages | P0 | Extract selected pages as one PDF or individual PDFs | Verify count/order and page contents |
| rotate-pdf | P0 | 90/180/270 degrees; all or selected pages | Verify rotation and visual orientation; other pages untouched |
| duplicate-pages | P0 | Duplicate selected pages at a chosen location | Verify repeated page labels and resulting count |
| reverse-pages | P0 | Reverse all or selected contiguous page sequence | Verify 1,2,3 becomes 3,2,1 |
| insert-pages | P0 | Blank pages or pages from another PDF; size/orientation and position | Verify page dimensions, insertion order and count |

Use QPDF first; use lopdf for supported custom operations. Test bookmarks, links, forms, annotations, page labels, mixed page boxes and document-level metadata; preserve what is supported and warn when an operation cannot preserve a feature. Warn before modifying signed PDFs; editing may invalidate signatures.

## 4.2 Convert to PDF

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| word-to-pdf | P1 | DOC/DOCX/ODT/RTF through LibreOffice; normal/export settings | Text and reference page layout verified on controlled fixtures |
| excel-to-pdf | P1 | XLS/XLSX/ODS; use existing print areas or selected supported export settings | Verify workbook fixture pages and values; no unexpected blank output |
| powerpoint-to-pdf | P1 | PPT/PPTX/ODP; slides and supported page settings | One expected page per selected slide; visual comparison |
| images-to-pdf | P0 | JPG/JPEG/PNG/WEBP/TIFF, multi-image order, page size, margins, fit/fill, orientation | Verify orientation, alpha background policy, TIFF frame handling or clear rejection, image order and dimensions |
| html-to-pdf | P1 | Local HTML file or pasted HTML, paper size, margins, orientation | Verify output text/layout; no external request, JS disabled or isolated |
| text-to-pdf | P0 | UTF-8 TXT, font, wrapping, page size, margins | Multi-page English/Arabic text, correct line order, no clipping |

Use shared image-to-PDF screen with format aliases in the tool registry if needed. Apply EXIF orientation, preserve appropriate image quality, cap decoded pixels, document transparency handling. LibreOffice requires a unique temporary user profile per independent job (or serialized operations), macros disabled via a hardened profile and external links/network disabled or isolated. Validate actual generated files, not merely its exit status. Missing fonts can cause differences; report this. HTML conversion must stay local even for malicious external URLs and embedded file references.

## 4.3 Convert from PDF

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| pdf-to-images | P0 | JPG/PNG/WEBP/TIFF, page range, DPI, JPEG quality, transparent/white background, one file per page | Verify file count, actual encoding, dimensions within rounding tolerance and visual content |
| pdf-to-text | P0 | UTF-8 text, page range, page separator, supported reading order | Exact expected text in known fixtures; scans clearly suggest OCR |
| extract-images | P0 | Extract embedded images, optional page selection, original encoded stream when safe or explicit decoded export | Correct image count and pixel equality on reference fixture; do not confuse with rendering page |
| pdf-to-word | P2 | Editable DOCX, paragraphs, images, tables when reliably detected, RTL | Open in independent Office reader; edit actual paragraphs; verify text and compare layout; report unsupported content |
| pdf-to-excel | P2 | Extract detected tables to editable XLSX; page range, preview, sheet mapping, manual column correction | Assert cell values, rows/columns and types; no formula execution from untrusted text |
| pdf-to-powerpoint | P2 | PPTX slides, best-effort editable text/shapes plus images; optional explicitly named image-only mode | Verify slide count, actual editable text on supported fixture and visual appearance |

For P2 implement a capability spike first: positioned text runs, reading order, line/paragraph reconstruction, column/table detection, images and normalized page geometry. Use deterministic heuristics and OOXML generation; no AI or cloud. Preserve Arabic shaping and bidirectional reading where possible. Do not advertise pixel-perfect conversion. A PDF with raster pages requires OCR or an explicit image-only mode. Never pass a raster-only DOCX/PPTX off as editable reconstruction. Do not claim full table extraction until fixture coverage supports it.

## 4.4 Optimize and repair

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| compress-pdf | P0/P1 | P0 structural lossless/content-preserving optimization; P1 optional lossy presets with image DPI/quality and preview | Visual equivalence for lossless fixture; output smaller on compressible file; larger output warning; text/search retained where supported |
| repair-pdf | P1 | Attempt structural recovery using QPDF; show warnings, never guarantee recovery | Recover known broken-xref fixture; unrecoverable file fails clearly |
| flatten-pdf | P1 | Flatten supported form/annotation appearances; warn about interactivity/signatures | Visual appearance retained; supported form widgets no longer interactive |
| pdf-to-pdfa | P1 | Explicit target, initially PDF/A-2b; conversion engine plus independent veraPDF validator | Report compliance only when independent validation passes; reject or label nonconforming results |

QPDF optimization is not equivalent to strong lossy compression. For advanced compression, license-review Ghostscript before distribution or implement a tested alternative image recompression path. Preserve original pages, transparency, color, forms and OCR where promised; explain any loss. Never upscale quality estimates, fake compression percentages or claim a guaranteed target size.

## 4.5 Edit PDF

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| edit-pdf | P0/P1 | Add text, images, basic shapes, freehand, comments/highlights; select/move/resize/delete; undo/redo; save as | Save and reopen output in independent viewer; objects/annotations persist at correct positions |
| watermark-pdf | P0 | Text/image watermark, page range, opacity, scale, angle, placement | Verify selected pages visually, including rotated/mixed-size pages |
| page-numbers | P0 | Start number, format, placement, margins, font, selected ranges | Verify actual number strings and position |
| crop-pdf | P0 | Interactive rectangle, apply to one/all/selected pages, reset | Verify page box geometry and visual crop; explicitly not secure removal |
| header-footer | P1 | Text/page number/date variables, margins and alignment | Verify correct substitutions and repeated placement |
| edit-metadata | P0 | Inspect/edit supported Info and XMP metadata fields | Verify expected metadata in independent parser, original unchanged |
| sign-pdf | P1 | Draw/type/import visual signature, placement and scale | Visible signature remains after reopen; clearly not certificate-based signing |
| redact-pdf | P1 | User selects rectangles or supported text matches; permanent removal | Verify protected canary text/images absent from output content, object streams, hidden layers, attachments and metadata; no overlay-only redaction |
| compare-pdf | P1 | Side-by-side visual/text comparison with synchronized navigation and changed-page indicators | Known inserted/deleted/changed pages identified; show explicit limitations and no unsupported claims |
| fill-pdf-form | P1 | Fill supported AcroForm fields, save, optional flatten | Reopen and verify field values and appearance; identify unsupported XFA |
| edit-original-text | P2 | Supported original text objects only; warn on unavailable fonts/encoding/complex layouts | Change actual source text, no hidden old text; verify extraction/appearance; unsupported cases rejected or explicitly use annotation mode |

Editor coordinates: store PDF-page-space coordinates in a canonical system, accounting for crop box, rotation, origin, zoom and DPR. Test round-trip mapping for all four right-angle rotations. Shape Arabic text correctly, embed licensed fonts when generating new elements, and test mixed-script text. Use vector overlays where possible; do not rasterize existing pages silently. For redaction, if true content-aware removal is not yet proven, an explicitly labeled destructive rasterized rebuild of sanitized pages may be implemented: burn redactions into pixels, rebuild a new PDF without old objects, metadata or attachments, then validate. Clearly warn of lost searchable text/vector fidelity and other document features; never retain an old OCR text layer. Disable secure redaction until its canary tests pass.

## 4.6 Security

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| protect-pdf | P0 | AES-256 password protection; password confirmation, user/owner permissions where supported | Wrong password rejected; correct password opens; encryption independently inspected |
| unlock-pdf | P0 | Remove encryption only for authorized documents with valid required credentials | Missing/wrong credentials fail; output opens without password and matches original content |
| pdf-permissions | P0 | Set supported owner permissions with explanation | Verify permission flags; explain that PDF reader restrictions are not strong DRM |
| remove-metadata | P0 | Remove supported Info/XMP and selected hidden metadata; report exclusions | Inspect independent parser for canary fields; no false total privacy guarantee |
| digital-signature | P2 | Certificate-based signing using a reviewed CMS/PKCS#7 implementation; local test certificates | Independent cryptographic verification of ByteRange, signature, and signed bytes; tampering detected |
| verify-signature | P2 | Distinguish integrity, trust chain, timestamp and revocation status | Valid, tampered, expired, untrusted and unknown revocation fixtures reported separately |

Password material must not enter logs, SQLite, crash reports, event payloads or command-line arguments where safer engine APIs/private input are available. Evaluate QPDF C API or supported private argument/input files with restrictive permissions and explicit cleanup. Do not promise secure memory erasure or SSD wiping. No password cracking or bypass. Offline certificate revocation/trust checks may be unknown; never show them as verified without evidence.

## 4.7 OCR

| ID | Priority | Feature and options | Acceptance test |
|---|---|---|---|
| ocr-pdf | P1 | Searchable PDF, page ranges, English/Arabic/mixed, DPI and orientation options, skip existing text | Known scan becomes searchable; visually matches expected output; mixed document retains original text pages |
| image-to-text | P1 | OCR image to UTF-8 text, preview, copy/save | Compare expected words and document character error rate on English and Arabic fixtures |
| scanned-pdf-to-text | P1 | Extract recognized text per page with separators | Correct page order and UTF-8; report per-page failure |

Render input pages using PDFium, feed bounded images to Tesseract; prefer text-only layer overlay with correct coordinate/DPI mapping on the original page where tested. If using Tesseract's image+text PDF output, explicitly label raster rebuild mode and warn about fidelity/links/forms loss. Skip existing text by default, avoid duplicate text, do not force OCR on digital pages. Provide a language pack manager with verified versions and offline installation instructions. OCR accuracy varies; report measured results, not a blanket guarantee.

## 4.8 PDF reader, application utilities

- Local multi-tab viewer, page navigation, zoom, fit page/width, rotate view (not file), thumbnail sidebar, outline, text search and selection, print and save a copy.
- Password prompt for encrypted documents; clear password when closing; safe external link confirmation; PDF JavaScript/eval and unnecessary external fetches disabled.
- File picker, native drop, multi-file selection, recent files, favorites, searchable tool catalog, processing history, output folder action, retry and cancel.
- Multiple-input support on applicable tools, with bounded concurrency; no separate automation or watched folders.
- Settings: language, appearance, default output folder, collision policy (ask/rename; overwrite only explicit), history enable/clear, cache limit/clear, concurrency, optional engines, update preferences, about/licenses.
- Persist useful settings and window geometry, not document contents. Recent/history off by default or explicitly opt-in; clear existing records independently. Never persist passwords.

# 5. UX and Design System

## 5.1 Visual direction

Modern native-feeling desktop workspace; neutral surfaces, restrained blue accent, clear visual hierarchy, compact spacing and readable tool descriptions. No marketing hero or copied iLovePDF interface. Suggested initial tokens: primary `#2563EB`, light background `#F8FAFC`, light surface `#FFFFFF`, light text `#0F172A`, dark background `#0F172A`, dark surface `#1E293B`, success `#16A34A`, warning `#D97706`, danger `#DC2626`. Define semantic CSS variables for every theme and test contrast. Use bundled, appropriately licensed Inter and Noto Sans Arabic or IBM Plex Sans Arabic. Prefer native title bar initially to preserve minimize/maximize, snap layouts and accessibility. If custom title bar is implemented, test all native window functions, high DPI and keyboard shortcuts.

## 5.2 Screens

| Screen | Required content and behavior |
|---|---|
| Home | Search, favorites, popular tools, categories, recent files (if enabled), privacy message |
| All tools | Filter by category, search in both languages, engine availability, keyboard navigation |
| Tool workspace | Breadcrumb/back, file area, preview/thumbnails, options panel, output picker, run button, job state |
| Page organizer | Virtualized page grid, drag and drop, keyboard reorder, multiselect, page actions, save |
| PDF viewer | Tabs, toolbar, page thumbnails/outline, canvas/text layer, search, safe link handling |
| PDF editor | Viewer plus editable overlays, toolbar, object selection/properties, undo/redo, save as |
| Job panel | Queued/running/finished/failed/cancelled jobs, real progress, cancel and result actions |
| History | Search/filter, open result if present, clear history, no stored secrets |
| Favorites | Add/remove/reorder frequently used tools |
| Settings | Language, theme, output preferences, resource controls, privacy, engines, updates |
| Engines | Installed/version/available/failed checks, safe installation instructions and opt-in downloads |
| About | Version, platform, project/repository links when known, licenses and acknowledgments |

Desktop layout: sidebar ~220 px, content flexible, options panel ~320 px when needed, minimum target window ~900×600 with collapsible panels. Use CSS logical properties for RTL; do not blindly mirror PDF pages or document direction. Text and tooltips must be translated. Native file paths, page labels and numerical controls must retain correct visual order in RTL. Support high DPI and 125–200% display scaling. Test Arabic and English at different window sizes, keyboard-only use, reduced motion, dark/light/system theme switching.

## 5.3 Reusable components

`AppSidebar`, `ToolCard`, `ToolSearch`, `ToolWorkspace`, `FilePicker`, `DropZone`, `FileList`, `PageRangeInput`, `ThumbnailGrid`, `PdfPreview`, `OutputPicker`, `JobProgress`, `ResultPanel`, `ErrorPanel`, `PasswordDialog`, `ConfirmOverwriteDialog`, `EngineMissingNotice`, `EmptyState`, `LoadingState`, `ThemeSelector`, `LocaleSelector`.

Tool screen flow: Select input → validate/preview → configure → choose destination → start job → show progress → validate result → open file/folder or retry. Show which settings will apply and show warnings before destructive transformations. Never label a disabled tool as available; display why, and how to enable it if appropriate.

## 5.4 Tool registry

Maintain one registry used by routing, search, dashboard, favorites and engine availability. Use a stable ID and translation keys, icon name, category, route, accepted formats, input multiplicity, required engines and supported platform. Runtime availability comes from backend capabilities and verification status, not a hardcoded `available: true`.

```ts
export type ToolCategory = 'organize' | 'convert' | 'optimize' | 'edit' | 'security' | 'ocr';
export interface ToolDefinition {
  id: string;
  category: ToolCategory;
  nameKey: string;
  descriptionKey: string;
  route: string;
  icon: string;
  acceptedExtensions: readonly string[];
  multipleInputs: boolean;
  requiredEngines: readonly string[];
  priority: 'P0' | 'P1' | 'P2';
}
```

Use Pinia stores `settings`, `files`, `jobs`, `viewer`, `tools`, `favorites`, `history`, `engines`. Keep per-tool form state local to its feature unless sharing is justified. Do not persist Pinia state blindly: settings and history are saved via explicit Rust repository commands. Unsubscribe IPC listeners when components unmount.

# 6. Rust Backend & IPC Contract

## 6.1 Commands

| Command group | Commands and responsibility |
|---|---|
| Files | `select_input_files`, `select_output_file`, `select_output_folder`, `release_file_grant`, `get_pdf_info`, `get_pdf_thumbnail` |
| Jobs | `start_job`, `get_job`, `list_jobs`, `cancel_job`, `subscribe_job_events` (or per-job Tauri Channel), `retry_job` with reauthorization |
| Engines | `list_engines`, `check_engine`, `verify_engine_package`, explicit opt-in install flow |
| Settings | `get_settings`, `update_settings`, `clear_cache` |
| History | `list_history`, `clear_history`, `list_recent_files`, `clear_recent_files` |
| Favorites | `list_favorites`, `set_favorites` |
| App | `get_app_info`, `open_result`, `reveal_result`, optional signed update commands |

Use a single `start_job` with a strongly typed discriminated union, not unrestricted engine calls. Feature-specific services wrap this command. A file ID returned from one grant must not automatically give permission to read its parent directory. Native open/reveal actions must validate result grants and avoid shell injection.

### Example contract (illustrative; adapt to actual Tauri APIs)

```ts
export interface FileRef {
  id: string;
  displayName: string;
  sizeBytes: number;
  pageCount?: number;
  encrypted?: boolean;
}
export type JobStatus = 'created' | 'validating' | 'queued' | 'running' |
  'verifying' | 'committing' | 'completed' | 'failed' | 'cancelled';
export type JobRequest =
  | { tool: 'merge-pdf'; inputs: { fileId: string; pages?: string }[]; outputGrantId: string }
  | { tool: 'rotate-pdf'; fileId: string; pages: string; degrees: 90 | 180 | 270; outputGrantId: string };
export interface JobEvent {
  jobId: string;
  sequence: number;
  status: JobStatus;
  progress: number | null;
  messageKey: string;
  completedUnits?: number;
  totalUnits?: number;
}
export interface AppError {
  code: string;
  messageKey: string;
  retryable: boolean;
  details?: Record<string, string | number | boolean>;
}
```

```rust
// Illustrative DTO; add every supported tool as a typed variant.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "tool", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum JobRequest {
    MergePdf { inputs: Vec<MergeInput>, output_grant_id: String },
    RotatePdf { file_id: String, pages: String, degrees: u16, output_grant_id: String },
}

// Validate degrees, page selections, permissions and engine availability in Rust.
// Do not copy incomplete examples into production without implementing referenced types.
```

Use serializable stable errors: `INVALID_INPUT`, `INVALID_PAGE_RANGE`, `FILE_NOT_FOUND`, `FILE_ACCESS_DENIED`, `FILE_CHANGED`, `UNSUPPORTED_FORMAT`, `PASSWORD_REQUIRED`, `INVALID_PASSWORD`, `ENGINE_MISSING`, `ENGINE_INCOMPATIBLE`, `ENGINE_TIMEOUT`, `ENGINE_FAILED`, `DISK_FULL`, `OUTPUT_EXISTS`, `OUTPUT_INVALID`, `RESOURCE_LIMIT`, `CANCELLED`, `INTERNAL_ERROR`. Never send raw stderr or sensitive paths to UI without redaction. Use localization keys for messages and accessible explanations.

## 6.2 Job manager

State machine: `created → validating → queued → running → verifying → committing → completed`; before final commit, permitted transitions to failed or cancelled. Commit phase must handle cancellation races consistently; do not label already committed output cancelled without reporting it. On restart, mark interrupted nonterminal jobs as failed/interrupted and clean owned staging areas; no automatic reruns on original files.

- Generate UUID per job. Register channel/subscription before initial events or expose a snapshot + monotonically increasing sequence to recover missed events.
- Use a bounded queue, worker semaphore, per-engine concurrency rules and timeout. Start with 1–2 heavy jobs concurrently; make limits configurable and benchmark before raising them.
- Run blocking work in isolated process or appropriate blocking workers. Cancel queued jobs immediately; for active sidecars terminate the owned process tree (Windows Job Object or supported equivalent) and wait before cleanup. For in-process calls without safe interruption, honestly indicate cancellation pending and discard results after return.
- Keep progress in real processed pages/units, or `null` for indeterminate. Report 100% only after verification/commit. Avoid artificial timers or fake percentage increments.
- Capture bounded output/exit status; treat warnings according to engine-specific documented exit conventions (e.g. QPDF warnings can accompany valid output); verify independently.
- For retry, require input grants to be still valid and revalidate file identity and changed content; don't reuse stale passwords.
- Handle partial multi-file completion with precise output list and error summary, not a misleading single success status.

## 6.3 Engine manager

Create typed adapters: `QpdfEngine`, `PdfiumEngine`, `LibreOfficeEngine`, `TesseractEngine`, `CompressionEngine`, `HtmlRenderer`, `PdfAValidator`. Define `EngineInfo`, `EngineHealth`, `EngineError` and engine-specific request/result types. Use traits only where needed; don't force unrelated engines into a generic conversion method.

Engine manifest includes ID, release version, architecture, source URL, archive SHA-256 (independently sourced/verified), expected executable/DLL, dependencies and license files. Core binaries should ship in application resources with matching architecture. Respect Tauri sidecar naming/target triple conventions. Resolve only absolute trusted engine paths; do not blindly execute the first PATH match or current-directory binary. Verify archives before safe extraction; reject traversal, unexpected executable entries, symlinks/junction escapes and oversized decompression. Validate native DLL version and architecture compatibility. On engine health check run a safe version/probe and a tiny functional smoke test when appropriate. Report `available`, `missing`, `incompatible`, `failed` or `disabled_by_license`.

Use `std::process::Command` or appropriate Tauri native adapter with separate validated arguments, never interpolated shell strings, `cmd /C`, PowerShell command injection or arbitrary executable arguments supplied by the frontend. Handle filenames beginning with `-`, spaces, Unicode and metacharacters safely according to engine CLI rules. Never rely solely on escaping shell strings. For PDFium enforce correct loader path and thread-safety model; test mixed concurrent requests. LibreOffice jobs need isolated profiles and generated outputs verified independently.

# 7. Data Storage & File Safety

Use Tauri app-local-data/cache paths, not hardcoded `C:\\` locations or the installed program directory. Example logical layout:

```text
app-local-data/
  database/app.db
  engines/             # optional engine packages only
  logs/                # rotating redacted logs
  jobs/                # owned per-job staging and recovery manifests
app-cache/
  thumbnails/          # bounded and clearable, opt-in persistent cache
  previews/
```

Original PDF content must not be stored in SQLite. Prefer in-memory previews by default for privacy; persistent cache is optional and clearable. Any temporary files can contain sensitive data, so restrict access to the current user, clean on completion/failure/cancel and on startup after confirmed ownership; do not follow links outside owned locations. Do not promise forensic secure deletion.

### 7.1 Initial SQLite migration (example)

```sql
PRAGMA foreign_keys = ON;
CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE favorites (
    tool_id TEXT PRIMARY KEY,
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    tool_id TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('created','validating','queued','running','verifying','committing','completed','failed','cancelled')),
    error_code TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    started_at TEXT,
    completed_at TEXT,
    duration_ms INTEGER
);
CREATE TABLE job_files (
    id INTEGER PRIMARY KEY,
    job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('input','output')),
    file_path TEXT NOT NULL,
    size_bytes INTEGER CHECK (size_bytes >= 0)
);
CREATE INDEX idx_job_files_job_id ON job_files(job_id);
CREATE INDEX idx_jobs_created_at ON jobs(created_at);
CREATE TABLE recent_files (
    file_path TEXT PRIMARY KEY,
    last_opened_at TEXT NOT NULL
);
CREATE TABLE engines (
    id TEXT PRIMARY KEY,
    version TEXT,
    installed_path TEXT,
    status TEXT NOT NULL,
    checked_at TEXT
);
```

Apply foreign keys for every connection, use parameterized SQL, migrations with transaction/version tracking, busy timeout and safe connection ownership. Use WAL only if appropriate for the storage/privacy model. Do not persist secrets or unrestricted job option JSON. History is opt-in; operational recovery state can use minimal non-sensitive per-job manifests independent of user history. Clearing history removes related rows and reports limitations of physical disk erasure. Test database migration from previous versions, concurrent operations and interrupted writes.

### 7.2 File and output lifecycle

1. Trusted file selection creates a read grant. Inspect actual content, signature/magic where applicable, type, permissions, size, page count and limits. Extension alone is insufficient.
2. Validate options/ranges, detect duplicate or conflicting output path, detect signed/encrypted files and prompt when needed. Resolve symlinks/reparse points and prevent traversal or aliasing of source and output. Revalidate grants and file identity just before processing and commit to reduce race risks.
3. Create unique job workspace; check disk space and reserve a bounded budget. Do not copy the entire source file if not necessary.
4. Run engine using only trusted paths/arguments. Write staging output, never to original.
5. Verify expected file type, nonempty result, structure, page counts, content and feature-specific properties. Handle malformed outputs and engine timeouts.
6. Commit safely with explicit no-clobber or user-approved overwrite. Do not remove an existing destination before a validated replacement is ready. Handle cross-volume saves and file lock errors without data loss.
7. Report output files and warnings; cleanup owned workspace and release references. Add history only if enabled.

# 8. Security, Privacy & Reliability

- Treat every PDF, image, Office and HTML file as hostile input. Keep patched parsing engines and enforce CPU, RAM, page, image pixel, process time, decompression and disk limits. Worker isolation should restrict filesystem/network access where feasible; verify and document platform-specific limitations. Never claim a sandbox that has not been implemented.
- Configure Tauri capabilities with least privilege; restrict navigation and new windows, validate IPC on backend, and enforce a restrictive CSP compatible with bundled assets and PDF.js workers. No remote scripts, fonts or analytics. Prevent renderer access to arbitrary local paths and credentials. Disable PDF scripting and unsupported actions; open external links only on explicit user consent.
- For Office/HTML conversion use isolated profiles and hardened network/macro/link settings; test with a local HTTP listener that no request leaves the converter for hostile content. If an engine cannot be safely configured, leave the risky mode disabled pending a real fix.
- Never execute embedded attachments, PDF JavaScript, macros, launch actions or external links automatically. Limit archive expansion and malformed image handling. Avoid unsafe Rust except audited FFI boundary wrappers.
- Protect user passwords and signing keys; use private engine interfaces, redact logs and avoid recording credentials in command histories. Don't commit secrets or user documents to Git. Use only generated test credentials and fixtures.
- Signed document modifications must warn that signatures may become invalid. Encryption permissions do not guarantee DRM. Redaction must remove underlying content, not just obscure it. Treat metadata cleaning as scoped, not a total guarantee unless independently verified.
- Updates must be signature-verified, optional, fail closed on signature failure and work without blocking offline processing. Keep updater signing keys outside the repository. Windows code signing and Tauri updater signing are separate controls.
- Provide `SECURITY.md`, a threat model, private vulnerability-reporting instructions once repository details exist, third-party dependency audit and documented limitations. No silent telemetry or crash reporting.

# 9. Implementation Milestones

Every milestone ends with a build, relevant tests and status update. Implement feature slices end-to-end rather than build all UI before the backend.

## M0 — Environment & technical spikes

- [ ] Inspect repository/OS and installed Rust, Bun, Windows build tools, WebView2, Git.
- [ ] Decide compatible dependency versions, lockfiles and engine pinning strategy.
- [ ] Create docs status/decisions/test report.
- [ ] Initialize Tauri 2 Vue/TS project and Cargo workspace; establish CI checks.
- [ ] Verify QPDF sidecar + PDFium native library on actual development target.
- [ ] Confirm license/redistribution constraints; choose default core without Ghostscript pending review.
- [ ] Demonstrate one real PDF merge via Rust and independently verify page order.

## M1 — Vertical slice & shared foundation

- [ ] App shell, routing, themes, English/Arabic + RTL, tool registry.
- [ ] File grants, native dialogs/drop, output staging and collision handling.
- [ ] Typed IPC, error model, job manager, cancellation/progress, engine health.
- [ ] SQLite migrations/settings/favorites/optional history.
- [ ] Real Merge PDF UI with input ordering, thumbnails, output path, progress, validation and open result.
- [ ] Unit, native integration and UI tests for the full slice.

## M2 — Viewer & page organization

- [ ] Local PDF.js viewer + bundled workers/assets, thumbnails and virtualized rendering.
- [ ] Page navigation, zoom, search, text selection, outline, rotate view, printing, tabs, password prompt.
- [ ] Split, organize, remove, extract, rotate, duplicate, reverse, insert.
- [ ] Test page order/content, mixed page sizes, Arabic paths, encrypted files, forms and signatures warnings.

## M3 — Core conversion, optimization & security

- [ ] PDF to images/text, extract embedded images, images/text to PDF.
- [ ] Content-preserving compression and output-size reporting.
- [ ] Protect/unlock PDF, permissions, metadata editing/cleaning.
- [ ] Large-file tests, cancellation, output collision and independent validation.

## M4 — Basic PDF editing

- [ ] Editor overlays: text, image, shape, freehand, supported comments/highlights.
- [ ] Watermark, page numbers, crop, header/footer, visual signature.
- [ ] PDF coordinate mapping, Arabic shaping, undo/redo, save and reopen tests.
- [ ] Form filling/flattening where supported.

## M5 — Optional standard engines

- [ ] LibreOffice: Word/Excel/PowerPoint to PDF.
- [ ] Local HTML-to-PDF with network isolation.
- [ ] Tesseract + English/Arabic packs, image/scan text and searchable PDF.
- [ ] Repair PDF with honest limitations; advanced compression if license/quality gate passes.
- [ ] PDF/A conversion and independent validation; safe redaction; comparison.
- [ ] Run actual engine tests with known fixtures; disable tools if dependencies are missing.

## M6 — Difficult standard tools (not AI)

- [ ] Prototype PDF layout reconstruction on varied native and scanned documents.
- [ ] Implement editable DOCX, detected table XLSX and editable PPTX in supported cases.
- [ ] Implement supported original-text editing with strict font/encoding checks.
- [ ] Implement certificate-based digital signatures and verification with reviewed crypto libraries.
- [ ] Validate outputs using independent readers/validators, record limitations, disable unsupported or failing functionality.

## M7 — Release hardening

- [ ] Security review, dependency audit, accessibility and RTL review, performance measurements.
- [ ] Verify all advertised tools against feature catalog; map each tool to tests/evidence.
- [ ] Run actual offline desktop smoke and integration tests on Windows.
- [ ] Build Core and redistribution-approved Full installers; portable archive where supported; MSI optional.
- [ ] Test clean Windows installation, first launch, engine availability, output processing, uninstall/reinstall and data retention.
- [ ] Optional signed updates after credentials and release source approved; test rejection of invalid signatures.
- [ ] Complete README, user/developer guides, license notices, release notes, known issues and final test report.

Do not mark a milestone verified solely because source files exist. P2 may require substantial independent engineering; record blockers instead of faking parity.

# 10. Testing Strategy & Mandatory Quality Gates

## 10.1 Test levels

| Level | Tool | Required evidence |
|---|---|---|
| Rust unit | `cargo test` | Range parsing, path grants, state transitions, DTOs, validation, error mapping |
| Rust integration | `cargo test` with real fixture files and engines | Real outputs, independent assertions, cancellation, failure handling |
| Vue unit/component | Vitest + Vue Test Utils | Forms, stores, options, accessibility, localization, error states |
| Browser E2E | Playwright using Vite test harness | User flows and presentation; mocked native integration explicitly labeled |
| Desktop E2E | Tauri WebDriver on supported Windows environment | Actual native app, IPC, engine execution, save/open output |
| Security regression | Rust integration + desktop harness | Hostile files, path traversal, injection, permissions, offline isolation, redaction |
| Performance | Criterion or reproducible benchmark runner | Time, peak memory, output size, hardware, engine version, fixture size |
| Packaging | Windows clean VM / runner | Install, launch, offline conversion, update and uninstall behavior |

Use a real engine-backed integration suite in CI for every tool advertised as available. Optional-engine tests must run on at least one approved fully provisioned target; a skip on the minimal CI job does not satisfy the release gate. For OS-native chooser automation, use a fixture-scoped test adapter or actual OS automation; no bypass compiled into production. Capture screenshots and logs from real desktop tests if available, with no user data. Keep UI mock tests separate from native tests.

## 10.2 Fixture inventory

Generate or use redistributable fixtures and document provenance. Never use private documents from the machine.

| Fixture | Cases |
|---|---|
| `pages-labeled.pdf` | 1/3/5 pages, known text labels, expected page order |
| `mixed-geometry.pdf` | A4/Letter/landscape, 0/90/180/270 rotations, crop/media boxes |
| `arabic-native.pdf` | Embedded Arabic fonts, mixed RTL/LTR and numbers |
| `english-scan.pdf`, `arabic-scan.pdf`, `mixed-scan.pdf` | Known ground-truth OCR text and page images |
| `mixed-text-scan.pdf` | Existing text plus scanned pages; avoid duplicate OCR |
| `encrypted.pdf` | Known test passwords, permissions and AES-256 |
| `signed.pdf`, `signed-tampered.pdf` | Test certificate only; verification and modification warning |
| `bookmarks-links-forms.pdf` | Navigation, annotations, AcroForm and unsupported cases |
| `broken-xref.pdf`, `truncated.pdf` | Recoverable and unrecoverable errors |
| `large-pages.pdf`, `large-images.pdf` | 1,000-page fixture and bounded large rasters |
| `redaction-canary.pdf` | Visible/hidden text, images, streams, metadata, attachments |
| `sample.docx`, `.xlsx`, `.pptx` | Known text, tables, charts, print settings and slide counts |
| `tables-and-columns.pdf` | Structured table/paragraph/column extraction reference |
| `hostile.pdf`, `hostile.docx`, `hostile.html` | Inert test payloads for scripting, macros, external URLs and file access |
| Unicode paths and filenames | Arabic, spaces, long paths, leading hyphens, shell metacharacters |

For each fixture store expected properties or golden images, not only byte hashes of nondeterministic outputs. Tests that compare rendering should tolerate small controlled differences across platform engines while identifying meaningful visual regressions. For lossless transformations test image similarity, text extraction and structural preservation as appropriate. Verify outputs using independent implementations where practical (e.g. QPDF structural check plus PDFium/PDF.js rendering; independent OOXML reader; veraPDF for conformance).

## 10.3 Cross-cutting test cases

- Empty input, nonexistent files, wrong file type, malformed headers, encrypted input with missing/incorrect password, invalid page ranges, duplicate inputs, zero-page outputs.
- Input file changed after selection, file locked, insufficient permission, destination already exists, output alias of input, symlink/reparse point escape, traversal attempt, denied file grant.
- Cancel queued/running work, timeout, engine crash, engine missing/incompatible, retry, close app during processing, restart recovery, disk full, partial batch failure, race at final commit.
- Unicode input/output filenames, mixed path separators, different storage volumes, removable/network paths only where supported.
- Ensure source SHA-256 unchanged for all non-in-place operations, verify no unexpected files created outside granted/work directories, verify temporary cleanup.
- CSP and IPC authorization, no external network requests during offline operation, no credentials or document text in logs/history, history opt-out and clear behavior.
- All locales complete, RTL logical layout, keyboard navigation, contrast and focus, screen scaling, window minimize/maximize/restore, switching themes and closing tabs.
- Malicious PDF actions and external links are not executed; untrusted Office macros and HTML remote requests do not execute; resource limits prevent runaway tasks.

## 10.4 Performance targets (initial budgets, not measured claims)

Define a reproducible baseline on Windows x64 with recorded CPU/RAM/storage, cold/warm cache and engine versions. Aspirational initial goals: cold start around 2–3 seconds on a reference SSD system; idle memory budget around 150–250 MB including WebView processes; interactive scrolling without sustained visible stutter; no blocking main thread during processing; thumbnail cache bounded by configured bytes; Core installer target around 100 MB excluding separately provisioned WebView2 and large optional engines. Measure actual results and revise documented budgets based on evidence. Never claim these targets as achieved without measurement. Test 1,000 pages, high-DPI images and multiple queued jobs; enforce safety limits instead of uncontrolled memory growth.

## 10.5 Development commands and quality gate

Initialize only if repository is empty; use the official project generator and select Vue/TypeScript/Bun. The following are setup examples, not commands that have been run for this specification:

```bash
bun create tauri-app
# Select Vue / TypeScript / Bun; use a valid reverse-DNS bundle ID.
bun install
bun run tauri dev
```

Configure Tailwind 4 using `@tailwindcss/vite` and `@import "tailwindcss";`. Initialize shadcn-vue with its documented CLI, using current compatible versions. Use Rust stable MSVC target, Microsoft C++ Build Tools/Windows SDK and WebView2 on Windows. Do not install system-wide prerequisites automatically without approval. Add `scripts/doctor.ps1`, `scripts/setup-engines.ps1`, `scripts/verify-engines.ps1`, `scripts/test-all.ps1`, `scripts/build-windows.ps1` with clear errors, pinned checksums, noninteractive CI support and no unverified execution.

Define actual package scripts `lint`, `format:check`, `typecheck`, `test:unit`, `test:e2e`, `build`, `tauri` and verify each exists before invoking it. Required final commands (adjust actual script names only if documented):

```bash
bun install --frozen-lockfile
bun run lint
bun run format:check
bun run typecheck
bun run test:unit
bun run test:e2e
bun run build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# Also run real engine integration tests and desktop WebDriver suite.
# Use actual documented flags/commands for the platform and optional engines.
bun run tauri build
```

Use dependency audits (`cargo audit`, compatible JS audit tooling), a license/SBOM inventory and CI artifacts. Check all applicable feature configurations, including optional engine adapters. Do not weaken lint rules or skip failures to reach a green report. Do not use `--all-features` if deliberately mutually exclusive features exist; test each supported configuration. Record commands, environment, exit statuses, pass/fail/skip counts and reasons in `docs/TEST_REPORT.md`. A test that was never executed must be marked NOT RUN. For final QA produce a table:

```text
Tool ID | Engine/version | Unit | Real integration | Desktop E2E | Output evidence | Status | Blocker
```

Provide a final summary with artifact paths that actually exist. A release is not verified until all advertised features pass their required tests, native Windows packaging is tested, and no critical or high-severity unresolved security or data-loss defect is known.

# 11. Packaging, Distribution & License Gates

- Core installer: Rust/Tauri executable, bundled UI, QPDF/PDFium and approved core resources/licenses. Use Windows NSIS EXE and optionally MSI. Include or document offline WebView2 runtime provisioning; default online bootstrapper alone is not an offline installation solution.
- Full installer: core plus redistribution-approved LibreOffice/Tesseract and required language data, optional compatible components. If redistribution is not cleared, provide a separately installed engine with explicit user setup instructions, not an unofficial bundle. No Ghostscript redistribution or integrated release dependency before license review.
- Portable ZIP: app and required relative resources, no registry-dependent assumptions. Document WebView2/system prerequisites and data location. If true portable storage is offered, require a writable directory and explicit opt-in; test on a clean system.
- Windows code signing and optional Tauri updater signing use separate secrets. If certificates are unavailable, produce local unsigned test artifacts if feasible, document SmartScreen implications, and do not claim a signed public release. Never publish without user authorization.
- GitHub Actions: pull-request lint/type/unit/integration gates, pinned or reviewed action versions, Windows native build/test job, optional Linux/macOS experimental jobs, release packaging only on approved tags. Separate untrusted PR jobs from secret-bearing release jobs. Upload test reports and checksums as CI artifacts, not user documents.
- Update checks are optional, disabled by default unless user enables them; verify signatures, report invalid update safely, keep old app usable, no forced update to access PDF tools.

### 11.1 License inventory

Proposed first-party license: Apache-2.0 or MIT, subject to owner approval. Use a permissive core and keep Ghostscript integration out of distributed builds until the product-level legal obligations are reviewed. Calling an engine as a separate process does not automatically resolve license obligations. If AGPL/commercial licensing is chosen later, document resulting distribution requirements. No final legal conclusion is implied by this technical plan.

| Component | Expected upstream license family (verify pinned version and bundled files) |
|---|---|
| Vue, Pinia, Tailwind CSS, shadcn-vue | MIT |
| TypeScript | Apache-2.0 |
| Tauri | MIT / Apache-2.0 |
| SQLite | Public domain (review wrapper/dependencies separately) |
| QPDF | Apache-2.0 |
| lopdf | MIT |
| PDF.js | Apache-2.0 |
| PDFium | BSD-style plus third-party notices |
| pdfium-render | Verify upstream license and exact release |
| Tesseract / traineddata | Verify Apache-2.0 and all distributed data notices |
| LibreOffice | MPL-2.0 and other applicable component licenses/conditions |
| Ghostscript | AGPL or commercial terms; explicit gate |
| veraPDF | Review exact package, license options and Java runtime distribution |
| Fonts / native DLLs / codecs | Verify every redistributed asset and include required notices |

Generate `THIRD_PARTY_NOTICES.md`, dependency list/SBOM, release source availability where applicable, and retain original license/copyright texts for redistributed binaries. A dependency being open source is not sufficient to conclude that its redistribution is compatible with the chosen project license.

# 12. Deliverables & Definition of Done

Expected repository deliverables:

- Actual Vue/Rust/Tauri source code with modular feature implementation.
- Stable tool registry and typed frontend/backend contracts; SQLite migrations.
- Verified engine manifest, setup/diagnostic scripts and reproducible builds.
- Generated fixture library and all automated tests; test reports and benchmark evidence.
- README with screenshots captured from the real running app, build/run instructions, feature availability table, system prerequisites and optional engine setup.
- `docs/ARCHITECTURE.md`, `docs/ENGINES.md`, `docs/SECURITY.md`, `docs/DECISIONS.md`, `docs/IMPLEMENTATION_STATUS.md`, `docs/TEST_REPORT.md`, `docs/RELEASE.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`, license notices and confirmed project license.
- Windows installer/portable artifacts when the environment supports actual builds and packaging; exact filenames, sizes and SHA-256 checksums.

Final response from Claude must explicitly include: what was implemented and verified; unimplemented or blocked features and why; actual tests run and their results; whether Windows desktop/installer tests were performed; exact local build/run commands; actual paths to output artifacts; unresolved bugs or license decisions; and next work items if needed. Do not say “all tests pass” if required tests are skipped or not run. Do not invent runtime screenshots, artifacts or benchmark data.

# 13. Official References

Use current documentation for the exact installed versions; these are reference entry points, not version pins.

- Feature baseline: [iLovePDF documentation](https://www.ilovepdf.com/help/documentation), [PDF24 Creator](https://tools.pdf24.org/en/desktop).
- Tauri: [Project setup](https://v2.tauri.app/start/create-project/), [Prerequisites](https://v2.tauri.app/start/prerequisites/), [Sidecars](https://v2.tauri.app/develop/sidecar/), [Capabilities](https://v2.tauri.app/security/capabilities/), [Windows installer](https://v2.tauri.app/distribute/windows-installer/), [Updater](https://v2.tauri.app/plugin/updater/).
- Frontend: [Vue](https://vuejs.org/), [Vite](https://vite.dev/), [Pinia](https://pinia.vuejs.org/), [Tailwind CSS](https://tailwindcss.com/), [shadcn-vue](https://www.shadcn-vue.com/), [Bun](https://bun.sh/), [PDF.js](https://mozilla.github.io/pdf.js/getting_started/).
- Rust/PDF: [QPDF CLI](https://qpdf.readthedocs.io/en/latest/cli.html), [QPDF repository](https://github.com/qpdf/qpdf), [lopdf](https://github.com/J-F-Liu/lopdf), [pdfium-render](https://docs.rs/pdfium-render/latest/pdfium_render/), [printpdf](https://github.com/fschutt/printpdf), [SQLite](https://sqlite.org/).
- Conversion/OCR: [LibreOffice CLI parameters](https://help.libreoffice.org/latest/en-GB/text/shared/guide/start_parameters.html), [LibreOffice PDF export parameters](https://help.libreoffice.org/latest/en-US/text/shared/guide/pdf_params.html), [Tesseract CLI](https://tesseract-ocr.github.io/tessdoc/Command-Line-Usage), [Tesseract language data](https://tesseract-ocr.github.io/tessdoc/Data-Files), [Ghostscript licensing FAQ](https://ghostscript.com/faq/), [veraPDF validation](https://docs.verapdf.org/validation/).
- Testing: [Vitest](https://vitest.dev/), [Playwright](https://playwright.dev/), [Tauri WebDriver](https://v2.tauri.app/develop/tests/webdriver/).

---

**End of specification. Begin implementation using Section 0, proceed milestone by milestone, and use the feature acceptance matrix as the completion contract.**
