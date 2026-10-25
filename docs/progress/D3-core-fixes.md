# D3 core fixes · main repo, for v1.2.0 (2026-10-25)

Agent: Opus. In `lectrice/` on `feature/desktop-support`, on top of D2's uncommitted work. Nothing committed,
pushed, stashed or switched.

## 1. `importPdf` sends bytes, not a File (WebKitGTK crash from D1)
| File | Change |
|---|---|
| `frontend/src/utils/multipart.ts` (new) | `serializeFormData(form) → { body: ArrayBuffer, contentType }`. Encodes through `new Response(form)`, so the browser picks the boundary and `Content-Type` matches the bytes. |
| `frontend/src/api/documents.ts` | `importPdf` builds the same `FormData`, serializes it, and posts the bytes with that `Content-Type`. One code path for web and desktop. |
| `frontend/tests/utils.test.ts` | Round trip: an invented 6-byte "PDF" → serialized → parsed back with `Response.formData()`; name, type and bytes match, the body is an `ArrayBuffer`, the header has a boundary. |

`new Response(form)` is used instead of D1's `new Request('about:blank', …)`: same result, no dummy URL.
Trade-off: the whole PDF is read into memory before sending (upload cap 200 MB), as the bridge already does.

**Web check (real stack, headless):** `target/release/lectrice-api` with `LECTRICE_STORAGE_DATA_DIR` = a scratch
folder (the user's library was not touched), Vite dev server (proxy to :7878), headless Chrome driven over CDP,
an **invented** one-page PDF set on the library's file input. Result: `POST /api/documents` with
`multipart/form-data; boundary=…` → **201**, the reader opened (`#/read/<id>`) and showed the invented text.
Nothing was played. The server log has no phrase of the invented text (only ids and byte counts). SIGTERM to the
server logged "Shutdown signal received" and "Server stopped" (Linux shutdown unchanged).

## 2. `lectrice-api` compiles for Windows
`backend/crates/lectrice-api/src/shutdown.rs`: `terminate()` is `#[cfg(unix)]` (SIGTERM, import moved inside); a
`#[cfg(not(unix))]` `terminate()` never resolves, so Windows stops on Ctrl+C only. Log text "Cannot listen for
SIGINT" became "Cannot listen for Ctrl+C".

Windows check: `rustup target add x86_64-pc-windows-msvc`, `cargo install --locked cargo-xwin --version =0.23.1`, then
```
DOCS_RS=1 cargo xwin clippy -p lectrice-api -p lectrice-domain -p lectrice-app -p lectrice-infra \
  --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```
Clean (default infra features = the desktop's: `pdfium`, `kokoro`, `sherpa-static`, `ffmpeg-export`, `time-stretch`).
The old `shutdown.rs` fails the same check with `E0432 unresolved import tokio::signal::unix`, so the check is real.
No other Windows compile errors in the core crates.

`DOCS_RS=1` makes the sherpa-onnx build script skip its native archive (fine for `check`/`clippy`, no linking). Without
it the script downloads the 123 MB win-x64 static archive; that download stalled here at 9 MB and was stopped (its
`.part` file removed). A real Windows **build** needs that archive: W2's `native/fetch.sh win-x64` +
`SHERPA_ONNX_ARCHIVE_DIR`.

## CHANGELOG (`[Unreleased]`, to be 1.2.0)
Core › Fixed: `lectrice-api` compiles for Windows. Web app: `importPdf` sends bytes.

## Checks
| Check | Result |
|---|---|
| `cargo fmt --check` | ok |
| `cargo clippy --workspace --all-targets -- -D warnings` | ok |
| `cargo test --workspace` | all pass |
| `cargo build --workspace`, `cargo build --release -p lectrice-api` | ok |
| Windows `cargo xwin clippy … -D warnings` (above) | ok |
| `npx tsc -b`, `npx oxlint`, `npm test` (24 pass), `npm run build` | all ok when run after the change |

Note: while finishing, another agent began adding desktop files to the frontend (`src/desktop/`,
`src/types/errors.ts`, `src/platform/*` importing a not-yet-written `../desktop/ui`). A later `tsc -b` failed only
on that missing module; my files have no errors, and oxlint + `npm test` still pass.
