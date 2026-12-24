# Security model and threat notes

## Assets
User documents (confidentiality, integrity of originals), passwords, the user's file system, and the machine (no code execution from documents).

## Controls implemented
| Area | Control | Evidence |
|---|---|---|
| File access | Webview never sends paths. Native dialogs / native drop create opaque grants; read and output grants are distinct kinds; grants are not directory permissions; identity (size+mtime) re-checked before processing (`FILE_CHANGED`). | `grants.rs` tests, `pipeline_tests.rs` |
| Originals | Engines write only to staging; output equal to an input is rejected; SHA-256 of sources unchanged after merge. | `organize.rs` test, pipeline tests |
| Overwrite | No-clobber commit via hard link; replace only after native save-dialog confirmation; collision rename. | `commit.rs` tests |
| IPC surface | Tauri capability `core:default` only; no fs/shell/dialog/opener permissions for JS; one typed `start_job` with a tagged union, unknown tools/fields rejected. | `tools.rs` test, `capabilities/default.json` |
| Process execution | Absolute trusted engine paths only (bundled resources or fixed install dirs, never PATH/CWD); arguments as separate values; no shell; Job Object kills process trees on cancel/timeout; bounded output capture. | `process.rs` |
| Passwords | Never logged, never in SQLite, never on command lines (QPDF argfile, zeroed and deleted), `Secret` type redacts `Debug` and zeroes on drop, removed from retry snapshots, cleared from the viewer on tab switch. | `jobs.rs`/`tools.rs`/pipeline tests |
| Errors | Engine stderr is redacted (drive paths removed) before reaching the UI. | `process.rs` test |
| Viewer | PDF.js with XFA disabled, no eval-based features configured, links never followed automatically: external links need confirmation and only http/https/mailto are opened (by Rust). | `commands.rs` test |
| CSP | `default-src 'self'`, no remote scripts/fonts, `object-src 'none'`, `frame-src 'none'`. | `tauri.conf.json` |
| HTML conversion | CSP injection, dead proxy, DNS disabled, throw-away profile; verified with a local listener. | `advanced.rs::html_to_pdf_is_offline_and_script_free` |
| Office conversion | Fresh hardened profile per job, macros disabled; proxy set to a closed local port, so LibreOffice's own web access fails (a setting of the program, not a firewall). | `office.rs` |
| Redaction | Rasterized rebuild with automated canary verification; optional new text layer made only of words outside the boxes, re-read and checked for the redacted terms. | `advanced.rs::redaction_removes_canaries_everywhere` |
| Engine installation | Only on the user's click after a confirmation that lists every file, host, size, license and the target folder. Pinned HTTPS URLs (redirects HTTPS-only) fetched by Windows' `curl.exe` from the system directory; exact size and SHA-256 must match before anything is unpacked or run; zip extraction refuses absolute/`..` paths and links; installs per user under `%LOCALAPPDATA%\Programs`, never into an existing folder, PATH untouched; staging deleted afterwards; removal only of folders carrying PDF Studio's marker file. Installers that request elevation (Tesseract) go through the Windows permission prompt; nothing elevates silently. | `install.rs` unit tests, `tests/install.rs` (real downloads and installs into a temporary folder) |
| Resource limits | Render pixel cap (120 MP), image decode limits (30k px side, 200 MP, 1 GiB alloc), text input 20 MB, viewer transfer 1 GiB, inline image 8 MiB, page counts validated. | `pdfium.rs`, `convert.rs` |

## Known limitations (not claimed)
- External engines are not sandboxed (Job Object = lifetime control only). A malicious PDF exploiting QPDF/PDFium would run with user rights.
- Temporary files may contain sensitive content while a job runs; they are deleted afterwards but no secure erasure is claimed.
- PDF permissions are advisory (not DRM). Metadata removal is scoped to the listed structures.
- Signed documents: modification warnings are shown. Signature verification is offline unless the online check is ticked; then the certificate issuer's servers are asked about revocation (they learn that this certificate is being checked, never the document). No answer is reported as "could not be checked". Without a trusted timestamp the signing time is the signer's claim.
- Trusted timestamps are optional per signature: a hash of the signature is sent to the chosen timestamp service (plain HTTP is usual for this protocol; the answer is signed and validated).
- Certificate signing: the PKCS#12 password is a `Secret` (never logged, removed from retry snapshots, UTF-16 copy zeroed after use); the private key is imported as an ephemeral CNG key and is never persisted. No claim is made about the security of the user's .pfx file itself.
- Updates (`updates.rs`, Tauri updater): off until the user agrees; HTTPS request to GitHub releases only, no documents, names or identifiers sent (GitHub sees the IP address, like any download). Every update must carry a valid minisign signature of the project key **and** be signed for the announced version, otherwise nothing is installed. Installing always needs a click and is refused while jobs run. The updater key has no password: its protection is the owner's Windows account.
- Engine downloads trust the pinned SHA-256 values in the app (checked against the vendors' published checksums or signatures when pinned); installers themselves are third-party code run with user rights (Tesseract's may ask for administrator rights). Pinned versions do not update automatically.

## Reporting
A private vulnerability-reporting channel will be published with the repository; until then report issues privately to the maintainers.
