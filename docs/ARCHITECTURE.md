# Architecture

```
Vue 3 UI (src/)  ──typed invoke / Channel──▶  Tauri commands (src-tauri/src/commands.rs)
                                               │  file grants (grants.rs) · settings/history (storage.rs, SQLite)
                                               ▼
                                     Job manager (jobs.rs): bounded semaphore, cancellation, sequence-numbered events
                                               ▼
                                     Tool executor (tools.rs): typed JobRequest union → engine operation
                                               ▼
                          pdf-engine crate (crates/pdf-engine): ops/{organize,convert,optimize,overlay,security,forms,redact,compare,ocr,office,html}
                                               ▼
                      QPDF CLI (argfile) · PDFium (serialized) · lopdf · printpdf · image-rs · rustybuzz · Tesseract · LibreOffice · Edge
                                               ▼
                          verify.rs (independent checks) → commit.rs (no-clobber commit beside the destination)
```

## Layers
- **UI (`src/`)** — presentation only. Tool registry (`src/tools/registry.ts`) drives routing, search, dashboard and the generic tool form. Availability comes from the backend (`tool_availability`). PDF.js renders the viewer and the interactive editors; it never mutates documents.
- **IPC** — `src/services/api.ts` is the only module calling `invoke`. Contracts: `src/types/contracts.ts`; a three-way snapshot test keeps them aligned with Rust (`tests/contracts/requests.json`).
- **App (`src-tauri/`)** — grants, jobs, storage, commit, availability. Capabilities grant only `core:default`; dialogs and opening files are done in Rust.
- **Engine (`crates/pdf-engine`)** — no Tauri dependency, fully testable with real engines (`cargo test -p pdf-engine`).

## Coordinates
Public page numbers are 1-based. Editor/overlay coordinates are *display space*: points, origin top-left of the displayed page (CropBox after /Rotate). PDF.js `getViewport({scale:1})` yields exactly this space; `overlay::PageGeom::display_matrix` maps it to PDF user space for all four rotations (unit-tested round trips).

## Job lifecycle
`created → validating (grants, aliasing) → queued (semaphore) → running (engine, real unit progress) → verifying (QPDF check + PDFium open + page counts / image decode / UTF-8) → committing → completed`. Failures carry stable error codes and a redacted detail; partially committed multi-file outputs are listed. Staging folders live in `app-local-data/jobs/<id>` and are removed after every job and at start-up.

## Storage layout (Tauri app-local-data)
`database/app.db` (settings, favorites, opt-in history/recent), `jobs/` (staging). No document content in SQLite.
