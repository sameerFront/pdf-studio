# Contributing

- Run `powershell -File scripts/doctor.ps1` first.
- Every tool needs: a typed `JobRequest` variant (Rust + `src/types/contracts.ts` + a sample in `src/types/contract-samples.ts`, then `bun scripts/export-contracts.ts`), a real engine operation in `crates/pdf-engine`, an integration test with generated fixtures and independent verification, a registry entry and both locale entries.
- Never add a tool as "available" without a passing real-engine test. Unavailable tools are disabled via `src-tauri/src/availability.rs`.
- Do not log passwords or document contents. Do not accept paths from the webview.
- Before a pull request: `powershell -File scripts/test-all.ps1` must pass.
