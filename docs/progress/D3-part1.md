# D3 part 1 · Workspace, Tauri-free adapters, composition root, native downloads (2026-10-24)

Agent: Opus. Nothing committed or pushed. The main repo was not edited.

## What was made

| Path | What |
|---|---|
| `Cargo.toml` | Workspace (edition 2024, `unsafe_code = "forbid"`, clippy `all`), members `crates/lectrice-desktop-infra`, `src-tauri`. Core deps `lectrice-domain/-app/-infra/-api` from `kia-salvati/lectrice` **tag `v1.1.0`**. |
| `rustfmt.toml` | Same as the main and Android repos (`max_width = 160`). |
| `.cargo/config.toml.example` | Now also sets `SHERPA_ONNX_ARCHIVE_DIR = native/downloads` (relative to the repo root), so the sherpa-onnx build script copies the checked archive instead of downloading it. |
| `.cargo/config.toml` (gitignored) | Copied from the example: the four crates point to `../lectrice/backend/crates/*`, i.e. the main repo's working tree on `feature/desktop-support` with D2's uncommitted v1.2.0 work. `Cargo.lock` shows them as `1.2.0` path crates. |
| `native/fetch.sh` | `native/fetch.sh [linux-x64\|win-x64]`: downloads sherpa-onnx 1.13.8 static + pdfium `chromium/7881` from the projects' GitHub releases into `native/downloads/`, checks each against `native/SHA256SUMS` (deletes a file that fails), unpacks only `libpdfium.so`/`pdfium.dll` + `LICENSE` into `native/lib/<target>/`. |
| `native/SHA256SUMS` | Four lines added (pdfium linux/win, sherpa linux static, sherpa win static MT), in W1's `downloads/<file>` format. Digests = GitHub's published asset digests (= spec §7). |
| `crates/lectrice-desktop-infra/` | No Tauri, depends only on `lectrice-domain` + tracing. See below. |
| `src-tauri/` (crate `lectrice-desktop`, lib only for now) | `composition/mod.rs` (the composition root), `composition/platform.rs` (the adapter table), `composition/tests.rs`. |

### `lectrice-desktop-infra`
- `folders.rs`: `BaseDirs { local_data, cache, logs }` (to be filled from Tauri's path API) → `DesktopFolders { library, models, cache, logs }`,
  `create_all()` (`StorageFailed` on error). Collision rule: when cache == local data (Windows), the cache gets `cache/`.
- `native.rs`: `pdfium_library(resource_dir)` = `<resources>/native/{DLL_PREFIX}pdfium{DLL_SUFFIX}`.
- `platform/mod.rs`: `FfmpegLocator` port, `FfmpegUnavailable { problem, fix }` (`NotFound` / `NotRunnable` / `MissingComponents`),
  the shared probe (`-hide_banner -encoders` / `-muxers`, needs `aac` and `ipod`), which takes the OS's process builder.
- `platform/linux.rs`: `SystemFfmpeg` (first executable `ffmpeg` on `PATH`, `PATH` injectable for tests); fix text:
  "Install ffmpeg: on Fedora `sudo dnf install ffmpeg-free`, on Debian or Ubuntu `sudo apt install ffmpeg`."
- `exporter.rs`: `UnavailableExporter` wraps `FfmpegExporter` when ffmpeg is unusable: new exports →
  `ExporterUnavailable` with the reason; earlier exports' files can still be measured/deleted.
- `logging.rs`: JSON lines (same format as the web server) to `<logs>/lectrice.<date>.log`, daily, 7 kept, `RUST_LOG` overrides.

### Composition root (`src-tauri/src/composition/`)
`start(folders, pdfium_library, ffmpeg_locator, engine_choice)`: create folders → `Storage::open` (library, audio cache,
pdfium, voice samples, export records, exporter) → load the engine if chosen (a failure only turns speech off) →
`assemble_services` → `exports.resume`. Settings as spec §3.4 (read-ahead 10, keep 60, cache 2048 MB, upload 200 MB,
`af_heart`, `short_file_names: false`, threads = half the CPUs within 2..8, provider `cpu`, time-stretch on).
`app_state(services)` gives the `lectrice_api` state; `dev_engine_choice()` reads `LECTRICE_DEV_MODEL_DIR` in debug
builds only. The only `cfg(target_os)` are in `composition/platform.rs` (a `compile_error!` for non-Linux until W2),
`desktop-infra/src/platform/mod.rs` and the test's native folder name.

## Deviations from the spec (on purpose)
- **No per-OS `DesktopPaths` / `NativeLibraries` adapters.** With the base folders from Tauri's path API, the layout is
  the same rule on both OSes (incl. the collision rule), and the pdfium file name comes from std's `DLL_PREFIX/SUFFIX`.
  Two identical OS adapters would be dead weight; only ffmpeg differs per OS (PATH vs bundled exe, `CREATE_NO_WINDOW`).
- **Folder meaning (§10 made precise):** the core appends its own subfolders, so core `data_dir` = `<local data>/library`
  (→ `library/library/<docId>`, `library/exports/`), core `cache_dir` = `~/.cache/app.lectrice.desktop` on Linux
  (→ `audio/`, `samples/`), `<local data>\cache` on Windows.

## Checks
| Check | Result |
|---|---|
| `native/fetch.sh linux-x64` | both archives downloaded from GitHub, checksums OK, `native/lib/linux-x64/libpdfium.so` + `pdfium-LICENSE` |
| `cargo build --workspace --all-targets` | ok (sherpa linked statically from `native/downloads`) |
| `cargo test --workspace` | 20 passed (15 infra, 5 composition incl. the real fp32 model from `../lectrice/models/` + system ffmpeg → `speechEngine: ready`). One early run had 3 composition tests fail at `start()`: pdfium binds once per process (`PdfiumLibraryBindingsAlreadyInitialized`). Fixed later in D1/D3: `composition::open_pdf_reader` opens it once, `start` takes the reader, tests share one (see `D3.md`). |
| `cargo clippy --workspace --all-targets -- -D warnings` | ok |
| `cargo fmt --check` | ok |

## Notes
- With the path override active, `Cargo.lock` has no git source/sha for the core crates; the frontend script must use
  `LECTRICE_MAIN_DIR` while the override is on (as the spec already says).
- A clean clone without `.cargo/config.toml` lets the sherpa crate download its archive itself (same official URL, not
  checksum-checked). W4's CI should set `SHERPA_ONNX_ARCHIVE_DIR` after running `native/fetch.sh`.
- win-x64 archives are pinned but not downloaded yet (`native/fetch.sh win-x64` in W2).
