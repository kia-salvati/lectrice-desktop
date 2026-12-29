# Lectrice Desktop: design spec (D0, 2026-10-24)

Status: **draft for the user's review.** Build agents follow `2026-10-24-desktop-plan.md`.
Read with: the main repo's `docs/2026-10-21-design-spec.md` (the web/backend contract),
`docs/2026-10-23-android-spec.md` §3 (two repos in sync) and `docs/android-logic/01-first-run-and-model-download.md`.

Words used here:
- **Main repo** = `kia-salvati/lectrice` (core, web server, web UI). **Desktop repo** = this repo.
- **Core** = `lectrice-domain`, `lectrice-app`, `lectrice-infra`. **Web layer** = `lectrice-api` (axum routes, DTOs).
- **Shell** = the program that hosts the core (the web server, the Android app, this desktop app).
- **Web view** = the browser engine inside the window: WebView2 (Edge/Chromium) on Windows, WebKitGTK on Linux.
- `UNVERIFIED` = I couldn't check it from here; the plan has a step that checks it.

---

## 1. Scope of desktop v1

The web app's features, as an installed program, with no terminal and no server to start:

- Library (recent documents, continue, remove with undo), open a PDF (button, file dialog, drag and drop).
- Reader: cleaned reading view, chapters panel, pill player (speed 0.75–2×, voices, read code & tables switch),
  10-minute read-ahead, ~1 h cache per book, reading position saved.
- Export **M4B only** (with the chapter marks), in the background, resumable after a restart. "Save as…" and
  "Show in folder" when it is done.
- **First run:** pick and download the voice model (full quality fp32 or smaller int8), with pause/resume, checksum,
  and "import from file" for offline installs.
- Windows 10/11 x64 and Linux x64. No macOS, no ARM, no GPU (all later).

Not in v1 (later, each its own step): auto-update, code signing, a storage screen, a tray icon, file associations
("Open with Lectrice"), media keys if they don't come for free (§11.5), GPU speech.

## 2. Decisions

| # | Topic | Decision | Who |
|---|---|---|---|
| 1 | Framework | Tauri 2 (2.12.x today), one app for Windows + Linux | user |
| 2 | Repo | own repo `lectrice-desktop`, push only `main` + tags, public, no book text | user |
| 3 | Core reuse | Cargo git deps pinned to a main-repo tag + gitignored path override; never fork | user |
| 4 | Clean architecture | OS differences only in adapters + the composition root (§3) | user |
| 5 | Export | M4B via the existing `AudioExporter` port (`FfmpegExporter`); Linux: system ffmpeg; Windows: bundled LGPL ffmpeg, checksum-verified | user |
| 6 | UI ↔ core | **In-process bridge:** a Tauri custom protocol (`lectrice://`) feeds requests straight into the existing axum router (no TCP port). A few Tauri commands for desktop-only things (§4) | proposed |
| 7 | Frontend | **One frontend:** the main repo's `frontend/`, built at the same commit as the Cargo pin; desktop-only code behind a small `platform` module (§5) | proposed |
| 8 | Native libs | sherpa-onnx **static** on both systems; pdfium as a bundled shared library (`.so` / `.dll`) found through Tauri's resource folder (§7) | proposed |
| 9 | Windows ffmpeg | **Our own minimal LGPL build** of an official FFmpeg release, cross-compiled here with mingw-w64 (~3–6 MB); fallback: a pinned BtbN LGPL build (§8) | proposed |
| 10 | Windows builds | Cross-build here with `cargo-xwin` + NSIS for fast tries; release builds on a GitHub Actions Windows runner; real tests on the user's Windows PC (§13) | proposed |
| 11 | Linux packages | `.rpm` + `.deb` + AppImage; built on Ubuntu 22.04 in CI for releases, `.rpm` locally on Fedora for testing (§12) | proposed |
| 12 | Model download | Rust downloader in the desktop repo; the official sherpa-onnx `kokoro-*-multi-lang-v1_0.tar.bz2` archives, SHA-256 pinned, resumable (§9) | proposed |
| 13 | Window | native title bar and borders, no menu bar, no tray, single instance, window size/position remembered (§11) | proposed |

## 3. Architecture

### 3.1 One picture

```
                 ┌────────────────────────── desktop window (web view) ───────────────────────────┐
                 │  main repo frontend/ (React)                                                  │
                 │   api/ (http client, unchanged)  ──fetch──►  lectrice://localhost/api/...      │
                 │   platform/desktop  ──invoke──►  Tauri commands (model, save export, app info) │
                 └───────────────┬───────────────────────────────────────┬────────────────────────┘
                                 │ custom protocol (in process)           │ IPC
   desktop repo ─────────────────▼───────────────────────────────────────▼────────────────────────
   src-tauri/ (crate lectrice-desktop: the shell)
     bridge/      Tauri request ⇄ axum Request, oneshot into the router; swaps router on engine reload
     commands/    thin controllers for the desktop-only commands
     composition/ THE composition root: picks per-OS adapters, calls lectrice_app::services::assemble
   crates/lectrice-desktop-infra/ (no Tauri, testable headless)
     platform/    DesktopPaths, PdfiumLocation, FfmpegLocator (Linux / Windows implementations)
     models/      ModelManifest, ModelInstaller (download, resume, verify, extract), installed.json
     logging      JSON lines to a rotating file
   ───────────────────────────────────────────────────────────────────────────────────────────────
   main repo (by tag):  lectrice-api (routes, DTOs, AppState, build_app)
                        lectrice-app (use cases, services::assemble)  →  lectrice-domain (ports)
                        lectrice-infra (Pdfium, Kokoro/sherpa-onnx, FfmpegExporter, Fs* stores, Sonic)
```

Dependencies point inward: `lectrice-desktop` → `lectrice-desktop-infra`, `lectrice-api` → `lectrice-app`,
`lectrice-infra` → `lectrice-domain`. Nothing in the core knows it runs in Tauri or on which OS.

### 3.2 Crates of the desktop repo

| Crate | Path | Holds | Depends on |
|---|---|---|---|
| `lectrice-desktop` (bin) | `src-tauri/` | `main.rs`, `tauri.conf.json`, capabilities, icons, the composition root, the bridge, Tauri commands, window and lifecycle handling | tauri + plugins, `lectrice-desktop-infra`, `lectrice-api`, core crates |
| `lectrice-desktop-infra` (lib) | `crates/lectrice-desktop-infra/` | per-OS adapters, the model installer, logging setup. **No Tauri**, so its tests run anywhere (incl. a Windows runner and Wine) | core crates, `reqwest`, `sha2`, `tar`, `bzip2`, `tracing-*` |

The Cargo workspace root is the repo root (like `lectrice-android`), `Cargo.lock` is committed, edition 2024,
`unsafe_code = "forbid"`, clippy `all = warn` (run with `-D warnings`), `license = "MIT OR Apache-2.0"`.

### 3.3 Ports the desktop adds (desktop repo only)

These are desktop-shell concerns, so they live here, not in the core:

| Trait | What it answers | Linux adapter | Windows adapter |
|---|---|---|---|
| `DesktopPaths` | data / cache / models / logs folders | XDG via Tauri's path API | Known Folders via Tauri's path API |
| `NativeLibraries` | where `pdfium` is | `<resources>/native/libpdfium.so` | `<resources>/native/pdfium.dll` |
| `FfmpegLocator` | which ffmpeg program to give `FfmpegExporter`, and whether it can make M4B | `ffmpeg` on `PATH`, then checks the `aac` encoder and the `ipod` muxer | `<resources>/native/ffmpeg.exe`, same checks |
| `ModelSource` | bytes of a model archive (supports `Range`) | `HttpModelSource` (reqwest) | same |

Each OS adapter is a struct behind `#[cfg(target_os = "...")]` in `crates/lectrice-desktop-infra/src/platform/`.
**Only the composition root picks them** (`platform::current()`); no other module has a `cfg(target_os)`.
Exception, by necessity: the Windows "no console window" flag for child processes lives inside the core's
`FfmpegExporter` (§8.4), because that is where the process is spawned.

### 3.4 The composition root (`src-tauri/src/composition/`)

Modelled on `lectrice-api/src/composition.rs` and `lectrice-android/rust/lectrice-ffi/src/composition.rs`:

1. Resolve folders (`DesktopPaths`), create them, start logging (§11.7).
2. Open the long-lived adapters once (`Storage`): `CachedLibrary<FsDocumentRepository>` (data), `FsAudioCache`
   (cache), `PdfiumTextSource` (from `NativeLibraries`), `FsVoiceSampleCache`, `FsExportRecordStore`,
   `FfmpegExporter` (program from `FfmpegLocator`; when missing it still builds, and exports answer
   `ExporterUnavailable`, as on the web server).
3. Load the engine if a model bundle is installed and active (`KokoroSpeechEngine`, variant from the bundle,
   `num_threads` = half the logical CPUs, at least 2, at most 8; provider `cpu`).
4. `lectrice_app::services::assemble(adapters, settings)`, then `exports.resume` (like the web server: an export a
   quit interrupted continues at once).
5. Build `lectrice_api::state::AppState { services, upload_max_bytes }` and
   `lectrice_api::app::build_app(state, allowed_origin)` → the `Router` the bridge serves.

**Engine reload** (model downloaded, switched or deleted): same rule as Android's `reload_engine`: take the write
lock, pause all exports (`PauseReason::EngineSwitch` via `pause_all`), drop the old services, load the new engine,
assemble again, build a new router and swap it into the bridge. Two models are never in memory at once.
If the desktop and Android keep the same reload code, it is a candidate for the core later (not needed now).

Settings (the web server's `config.toml` values, as constants in the composition root): read-ahead 10 min,
keep 60 min per book, cache cap 2048 MB, upload cap 200 MB, default voice `af_heart`, `short_file_names: false`
(two bundles can exist, so file names carry the engine id).

## 4. How the UI talks to the core

### 4.1 Options

| | (a) Embedded axum server on `127.0.0.1:<random>` | (b) Tauri commands calling `Services` | (c) **Custom protocol → axum router (in process)** |
|---|---|---|---|
| How | spawn `axum::serve` on a random loopback port; the web view fetches it | one `#[tauri::command]` per route; a TS client that `invoke`s | `register_asynchronous_uri_scheme_protocol("lectrice", …)` turns each request into an axum `Request` and calls `router.oneshot()` |
| Frontend change | base URL only | a new `LectriceApi` implementation (~13 calls) and new DTO mapping | base URL only |
| Contract | the same HTTP contract (spec §7) | a second contract (command names, args, errors) to keep in step | the same HTTP contract |
| Security | an open port: any local program, and any web page in the user's browser (DNS rebinding, CSRF), can reach it unless we add a per-launch token + `Host` checks; `<a download>` links can't send a header, so the token leaks into URLs | no port; Tauri capabilities gate each command | no port; nothing outside the app can reach it; only our own bundled page is ever loaded (§4.5) |
| Binary data (WAV, PDF) | plain HTTP | raw `tauri::ipc::Response` / raw request bodies; works, more glue | plain `Request`/`Response` bytes |
| Streaming | yes | no (whole payloads) | no (whole bodies). Fine: a sentence is ~0.5 MB WAV, a document JSON a few MB. The big M4B never goes through it (§4.4) |
| Effort | low | high | low (one ~150-line bridge + its tests) |
| Risk | low | low | WebKitGTK must hand request bodies to custom schemes (API since WebKitGTK 2.40; Fedora 44 and Ubuntu 22.04-updates are newer) and CORS between `tauri://` and `lectrice://` must work. **UNVERIFIED**, checked first (plan D1) |

### 4.2 Recommendation: (c), the in-process bridge, plus a few commands

- It keeps **one contract and one frontend**: the same routes, DTOs, error registry and tests as the web server.
  `lectrice-api` already exposes what is needed (`AppState`, `app::build_app`, `routes`), so **no main-repo change**
  is needed for the bridge.
- No open port, no token, no `Host` checks.
- **Fallback** if D1 shows WebKitGTK drops request bodies or CORS can't be made to work: (a) with a 256-bit
  per-launch token in an `X-Lectrice-Token` header, a `Host: 127.0.0.1:<port>` check, and the export download done
  by the `export_save_as` command (never a URL). Same frontend change (base URL + one header).

### 4.3 The bridge (`src-tauri/src/bridge/`)

- URL per OS (Tauri's rule): Linux `lectrice://localhost/api/...`, Windows `http://lectrice.localhost/api/...`.
  The frontend gets it from `convertFileSrc('api', 'lectrice')` (`@tauri-apps/api/core`), so it never guesses.
- The page's own origin per OS: Linux `tauri://localhost`, Windows `http://tauri.localhost` (dev:
  `http://localhost:5173`). That exact origin is passed to `build_app` as the CORS allowed origin; the router's
  `CorsLayer` answers preflights.
- Handler: copy method, path + query, headers and body into `axum::http::Request<Body>`; run
  `router.clone().oneshot(req)` on `tauri::async_runtime`; collect the body (cap 64 MB: larger is `Internal`, logged);
  copy status, headers and body into the Tauri response. Requests whose host isn't `localhost` /
  `lectrice.localhost` get 404. The router sits behind an `RwLock<Router>` so an engine reload can swap it.
- Logging: the router's own request logging already logs method, path ids and latency (never bodies).
- Tests (no web view): build the router with fakes (`lectrice-api`'s pattern) and check GET JSON, POST multipart,
  PUT, DELETE, a WAV body, an error body, CORS preflight, wrong host, body cap.

### 4.4 Desktop-only Tauri commands (`src-tauri/src/commands/`)

Thin controllers: validate input, call the desktop infra or a core use case, map errors to the registry shape
(`{ error: { name, code, message } }`, same names as the core's `ErrorName`).

| Command | Does | Notes |
|---|---|---|
| `app_info()` | app version, `CORE_VERSION`, OS, export available (+ why not) | for About and the export panel |
| `model_status()` | bundles (installed / size / active), engine status (`missing` / `loading` / `ready` / `failed`), download state | first-run gate |
| `model_download_start(bundleId)` / `model_download_pause()` / `model_download_cancel()` | §9 | progress as the `model-download` event, ≤ 4 per second |
| `model_import()` | opens the native file dialog (Rust side), verifies and installs an archive | offline install |
| `model_activate(bundleId)` / `model_delete(bundleId)` | switch (engine reload), delete a bundle not in use | |
| `export_save_as(exportId)` | native "Save as" dialog (default name from the title + voice, `.m4b`), **moves** the file there (rename, else copy + delete across disks), then `MarkExportSaved { uri: <path> }` | like Android's "Save to Audiobooks" (moves). Returns the path, or nothing if cancelled |
| `export_reveal(exportId)` | shows the file in Explorer / the file manager (`tauri-plugin-opener` `reveal_item_in_dir`) | works for app storage and saved paths |
| `open_link(linkId)` | opens one of a fixed list of URLs (releases, licenses) in the system browser | never a free-form URL |

Every command is listed in the app's capability file; no plugin permission is granted to JavaScript directly
(dialogs open from Rust).

### 4.5 Security settings

- `app.security.csp`: `default-src 'self'; script-src 'self'; connect-src 'self' ipc: http://ipc.localhost lectrice:
  http://lectrice.localhost; media-src 'self' blob:; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline';
  object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`
  (`'unsafe-inline'` only for styles; the last three were added on 2026-11-13: no `<base>`
  can redirect relative URLs, no form can post anywhere, and no page can frame the app).
- The app's data, cache and log folders are created `0700` on Linux (and set to it at every start); a "Save as…"
  export is `0600` (S11). On Windows they are under the user's own `%LOCALAPPDATA%`.
- Only the bundled frontend is ever loaded. Navigation to any other origin is cancelled (`on_navigation`); external
  links (licenses, releases) open in the system browser through one command that only accepts a fixed list of URLs.
- `withGlobalTauri: false`, asset protocol off, no `fs`/`shell` plugin. Capabilities: the main window only,
  `core:default` + our commands.
- The custom protocol is reachable only from inside the app's web view. Inputs are validated by the existing route
  DTOs.

## 5. Where the frontend lives

### 5.1 Options

| Option | For | Against |
|---|---|---|
| git submodule of the main repo | one pinned commit | a second pin next to Cargo's (they can drift); submodules are easy to get wrong |
| npm package published from the main repo | normal npm flow | needs a registry or tarball releases; npm can't install a git **subfolder** |
| move the frontend to a shared package/repo | clean in theory | moves code and history for no gain; the web app's build changes |
| **build it from the main repo at the commit Cargo already pins** | **one pin for core + UI**; nothing moves; the web app is untouched | a small script |

### 5.2 Recommendation: build from the pinned commit

`scripts/build-frontend.sh` (and a `.ps1` twin for the Windows runner):

1. **Which commit:** read the `lectrice-api` source line from `Cargo.lock`
   (`git+https://github.com/kia-salvati/lectrice?tag=vX.Y.Z#<sha>`). That is the only pin.
2. **Where:** if `LECTRICE_MAIN_DIR` is set (local dev, e.g. `../lectrice`), use that folder as it is (like the
   `.cargo/config.toml` override; it prints a warning when its HEAD differs from the pin). Otherwise clone the main
   repo into the gitignored `.main-repo/` and check out `<sha>` (fails if the tag no longer points there).
3. **Build:** `npm ci && npm run build -- --mode desktop` in `<main>/frontend`, copy `dist/` to this repo's `dist/`
   (gitignored). `tauri.conf.json`: `build.frontendDist = "../dist"`, `beforeBuildCommand` runs the script.
4. **Dev:** `beforeDevCommand` runs `npm run dev -- --mode desktop` in `<main>/frontend`, `devUrl =
   http://localhost:5173`; debug builds allow that origin in CORS. If the custom-scheme fetch from an `http://`
   page fails on WebKitGTK (D1 checks), dev uses `vite build --watch` into `dist/` instead.

### 5.3 Frontend changes needed (main repo, released in the next main-repo tag, `v0.3.0`)

- `src/platform/`: a `Platform` interface with `web` and `desktop` implementations, picked by `VITE_PLATFORM`
  (`.env.desktop` sets `VITE_PLATFORM=desktop`, `VITE_API_MODE=http`). Desktop-only code is loaded with a dynamic
  `import()`, so the web build never contains `@tauri-apps/api`.
  - `apiBaseUrl()`: web `'/api'`; desktop `convertFileSrc('api', 'lectrice')`.
  - `exportFormats`: web `['mp3','m4b']`; desktop `['m4b']`.
  - `saveExport(id)`, `revealExport(id)`: desktop only (web keeps the `<a download>` link).
  - `modelSetup`: desktop only (§9 screens).
- `config/env.ts`: the API base comes from the platform instead of the constant.
- First-run gate in `App.tsx`: on desktop, if `model_status()` isn't `ready`, show the model screens.
- `navigator.mediaSession` (play/pause/next/previous + title): useful on the web too (§11.5).
- The existing drag-and-drop zone keeps working on desktop because the window sets `dragDropEnabled: false` (§11.4).

Logic goes to Opus; new screens and their styles follow the design flow (§16).

## 6. Two repos in sync (copied from the Android spec §3)

- `src-tauri/Cargo.toml`:
  ```toml
  lectrice-domain = { git = "https://github.com/kia-salvati/lectrice", tag = "v0.2.0" }
  lectrice-app    = { git = "https://github.com/kia-salvati/lectrice", tag = "v0.2.0" }
  lectrice-infra  = { git = "https://github.com/kia-salvati/lectrice", tag = "v0.2.0" }   # default features: all
  lectrice-api    = { git = "https://github.com/kia-salvati/lectrice", tag = "v0.2.0" }
  ```
  `lectrice-api` is new compared with Android: the desktop reuses the web layer.
- `.cargo/config.toml` (gitignored, `.example` committed) patches all four to `../lectrice/backend/crates/...`.
- **Until the main repo has the changes in §5.3 and §8.4 (tag `v0.3.0`), the desktop builds through the path
  override**, exactly as the Android spike did before `v0.2.0`. Then it pins `v0.3.0`.
- Core or frontend changes go to the main repo first (tests, its CHANGELOG, a tag). The desktop then bumps the tag,
  runs `cargo update -p lectrice-domain -p lectrice-app -p lectrice-infra -p lectrice-api`, rebuilds the frontend,
  and runs its checks. Each desktop release notes the main-repo tag ("Core + UI: v0.3.0") in its CHANGELOG.
- Both apps produce the same saved document for the same PDF (`cleaner_version` and engine ids belong to the core).
- The desktop and the web server keep **separate libraries** (different folders): two processes must never write
  the same files.

## 7. Native libraries per OS

| Library | Linux x64 | Windows x64 | How the app finds it |
|---|---|---|---|
| sherpa-onnx 1.13.8 + onnxruntime + espeak-ng | **static** (`sherpa-onnx-v1.13.8-linux-x64-static-lib.tar.bz2`, 23.0 MB, GitHub digest `sha256:e1fdc5b6…b4c5a6`); links `libstdc++` dynamically | **static** (`…-win-x64-static-MT-Release-lib.tar.bz2`, 123 MB, `sha256:56ffcf3c…d534eaf`): built with `/MT` (static C runtime), so the app must also use the static C runtime: `build.windows.staticVCRuntime = true` in `tauri.conf.json` (Tauri's own switch). Fallback: the shared archive (8.0 MB, `sha256:b8eedf41…a0b9e7`: `sherpa-onnx-c-api.dll` + `onnxruntime.dll` next to the exe, `shared` feature) | inside the exe; nothing at runtime |
| PDFium `chromium/7881` (bblanchon pdfium-binaries, BSD-3) | `pdfium-linux-x64.tgz` 3.6 MB, `sha256:1470e21b8b4a3b4ad7f85684e2da11d94f3b69a86d81dee11b9b6709d927ac1d` → `lib/libpdfium.so` | `pdfium-win-x64.tgz` 3.7 MB, `sha256:73cc0de638ac2095e7445bf56a38200a5b7c7ca0e9f4ba144598f2457377ac08` → `bin/pdfium.dll` | Tauri `bundle.resources` → `native/`; at runtime `app.path().resource_dir()/native/<file>` → `PdfiumTextSource::new(path)` |
| FFmpeg (export) | the system's `ffmpeg` (not shipped) | our `ffmpeg.exe` (§8) in `bundle.resources` → `native/` | `FfmpegLocator` |

- The sherpa-onnx crate downloads its archive at build time. To pin it like everything else, `native/fetch.sh`
  downloads the archives into `native/downloads/`, checks them against `native/SHA256SUMS`, and the build sets
  `SHERPA_ONNX_ARCHIVE_DIR=native/downloads` (the crate's own offline switch). Digests above are GitHub's published
  asset digests, read 2026-10-24.
- Same version as the main repo (`pdfium_7881` feature of `pdfium-render 0.9.4`, sherpa-onnx `=1.13.8`).
- All downloads come from GitHub releases of the projects themselves.

## 8. Export (M4B) and ffmpeg

### 8.1 Linux: the system ffmpeg

- `FfmpegLocator` finds `ffmpeg` on `PATH`, then runs `ffmpeg -hide_banner -encoders` / `-muxers` once and checks
  for the `aac` encoder and the `ipod` muxer (Fedora's `ffmpeg-free` 8.0.1 on this laptop has both: checked).
- Missing or unfit → exports answer `ExporterUnavailable`; `app_info()` says why, and the export panel shows a
  short message with copy-paste commands: Fedora `sudo dnf install ffmpeg-free`, Debian/Ubuntu
  `sudo apt install ffmpeg`. The `.deb`/`.rpm` list ffmpeg as **recommended**, not required.

### 8.2 Windows: our minimal LGPL build (recommended)

- Source: the official FFmpeg release tarball from `ffmpeg.org/releases/` (8.0.x at D-step time), checked with its
  published GPG signature (`.asc`, FFmpeg release key) **and** pinned by SHA-256 in `native/SHA256SUMS`.
- `native/ffmpeg/build-windows.sh` cross-compiles it here with Fedora's `mingw64-gcc`, statically, with only what
  `FfmpegExporter` uses:
  `--target-os=mingw32 --arch=x86_64 --cross-prefix=x86_64-w64-mingw32- --disable-everything --disable-autodetect
  --disable-network --disable-doc --disable-ffplay --disable-ffprobe --disable-gpl --disable-nonfree
  --enable-protocol=file,pipe --enable-demuxer=concat,wav,ffmetadata --enable-decoder=pcm_s16le --enable-encoder=aac
  --enable-muxer=ipod,mp4 --enable-filter=aresample,aformat,anull --enable-swresample --extra-ldflags=-static`
  (the exact list is confirmed by running the core's export tests against a Linux build made with the same flags).
- Result: one `ffmpeg.exe`, expected 3–6 MB (UNVERIFIED until built), versus ~170 MB zips for full builds.
- Why not a prebuilt: BtbN's LGPL builds are trustworthy (daily CI on GitHub, a `checksums.sha256` per release,
  monthly builds kept two years), but `ffmpeg-n8.1-latest-win64-lgpl-8.1.zip` is 170 MB (the shared variant 81 MB);
  and building it ourselves makes the LGPL duty easy: we publish the exact source and the build script.
  **Fallback:** a pinned, dated BtbN `win64-lgpl` build, its `ffmpeg.exe` pinned by SHA-256 (cross-checked with
  that release's `checksums.sha256`).
- The bundled exe is checked against its SHA-256 at build time (bundling refuses a mismatch). Not re-hashed at each
  start (the installer is the trust boundary).

### 8.3 Better M4B options looked at

- **Windows Media Foundation** (the OS's own AAC encoder, licensed by Microsoft): no ffmpeg at all on Windows, but
  it needs unsafe COM code, a second encoder path, and our own MP4 chapter writing. Not worth it for v1; kept as a
  later option if size or AAC licensing ever matters.
- A pure-Rust AAC encoder: none mature. So ffmpeg stays, and the `AudioExporter` port doesn't change.

### 8.4 One core fix needed (main repo, patch)

`FfmpegExporter` spawns `ffmpeg` with `std::process::Command`. From a Windows GUI app this flashes a console window
for every export. Fix in `lectrice-infra/src/export/ffmpeg.rs`: on Windows, set `CREATE_NO_WINDOW` (`0x08000000`)
through `std::os::windows::process::CommandExt::creation_flags` (safe code, `#[cfg(windows)]`, one helper used by
both `Command::new` calls). Released with the frontend changes as main-repo `v0.3.0`. Checked: the concat list
quoting already handles Windows paths (backslashes are literal inside `'…'`), and export file names use only
`[A-Za-z0-9._-]`.

## 9. First run: the voice model

### 9.1 What is downloaded

The same model the desktop already uses (`models/kokoro-multi-lang-v1_0/`), as the **official sherpa-onnx archives**
(GitHub release `k2-fsa/sherpa-onnx` tag `tts-models`; GitHub digests read 2026-10-24):

| Bundle id | Archive | Download | Installed (trimmed) | Engine id |
|---|---|---|---|---|
| `kokoro-en-v1_0-fp32` "Full quality" | `kokoro-multi-lang-v1_0.tar.bz2` | 349.9 MB, `sha256:c5f7e2d2caf082bc1d20fb70334a61d99d20b484500aad32e7cf84c128ea3298` | ~384 MB | `kokoro-v1.0` |
| `kokoro-en-v1_0-int8` "Smaller" | `kokoro-int8-multi-lang-v1_0.tar.bz2` | 132.3 MB, `sha256:4c3052abaa60943a341f193888cf6abd68787dae6ab8ae5c925a706caa247e4e` | ~173 MB | `kokoro-v1.0-int8` |

Kept from the archive: `model.onnx` or `model.int8.onnx`, `voices.bin`, `tokens.txt`, `lexicon-us-en.txt`,
`lexicon-gb-en.txt`, `espeak-ng-data/` (355 files), `LICENSE`, `README.md`. The Chinese files are skipped.
Why archives and not Android's single files: one file to resume, no hosting of our own, and 355 espeak files would be
355 downloads. A desktop has no trouble unpacking `.tar.bz2` (pure-Rust `tar` + `bzip2` crates).

The manifest (`crates/lectrice-desktop-infra/src/models/manifest.json`, compiled in) has per bundle: id, variant,
display name, archive URL, size, SHA-256, the files to keep. **The app trusts only these hashes.**

### 9.2 How it downloads (same state machine as Android, file 01 §3.3)

- `Choosing → Downloading ⇄ Paused → Verifying → Ready`, plus `Failed`, `NoSpace`, `EngineFailed`,
  `WaitingForNetwork` (on network errors, retry with backoff 30 s → 5 min).
- Writes `<models>/<bundleId>.download/archive.part`; resumes with `Range: bytes=<size>-` (206 → append,
  200 → restart). SHA-256 is computed while streaming (the existing `.part` is hashed first on resume).
  GitHub's asset host honouring `Range` is UNVERIFIED (D4 checks; without it a pause restarts the file).
- Space check before start/resume: archive left + installed size + 200 MB free, else `StorageFull`
  (free space via the `fs4` crate or `statvfs`/`GetDiskFreeSpaceEx` behind `DesktopPaths`; chosen in D4).
- Hash match → unpack only the listed entries into `<models>/<bundleId>.unpack/` (refuse `..`, absolute paths and
  links), rename to `<models>/<bundleId>/`, write `installed.json` last (the "installed" marker), delete the archive.
  Mismatch → delete, retry once, then `ModelChecksumMismatch`.
- Then activate (if none is active) and reload the engine (§3.4).
- **Import from file:** pick a `.tar.bz2`; its SHA-256 must equal a manifest entry; then as above.
- Proxy: `reqwest` honours `HTTPS_PROXY`. TLS: rustls with the OS certificate store (`rustls-platform-verifier`).
- Errors use the core's names: `ModelMissing` 4001, `ModelDownloadFailed` 4002, `ModelChecksumMismatch` 4003,
  `StorageFull` 4004, `FileUnreadable` 4006.
- Dev shortcut (debug builds only): `LECTRICE_DEV_MODEL_DIR=../lectrice/models/kokoro-multi-lang-v1_0` skips the
  download.

## 10. Folders

Tauri identifier `app.lectrice.desktop` (it names the folders, so it must not change after the first release).

| What | Linux | Windows |
|---|---|---|
| Library (core `data_dir`: documents, export records, export files, parts) | `~/.local/share/app.lectrice.desktop/library/` | `%LOCALAPPDATA%\app.lectrice.desktop\library\` |
| Voice models | `~/.local/share/app.lectrice.desktop/models/<bundleId>/` | `%LOCALAPPDATA%\app.lectrice.desktop\models\<bundleId>\` |
| Audio cache + voice samples (core `cache_dir`) | `~/.cache/app.lectrice.desktop/audio/` | `%LOCALAPPDATA%\app.lectrice.desktop\cache\audio\` |
| Logs | `~/.local/share/app.lectrice.desktop/logs/` | `%LOCALAPPDATA%\app.lectrice.desktop\logs\` |
| Window state (plugin) | Tauri's app config dir | Tauri's app config dir |
| Saved exports | wherever the user saves them (default folder: Music) | same |

- `%LOCALAPPDATA%`, not `%APPDATA%` (Roaming): models and the cache are large and must not roam.
- On Windows Tauri's cache dir and local data dir are the same folder, hence `cache\` inside it. `DesktopPaths`
  hides this; paths come from Tauri's path API (`app_local_data_dir`, `app_cache_dir`, `app_log_dir`), never typed.
- Uninstall: the NSIS uninstaller offers to delete app data (Tauri's built-in checkbox); `.deb`/`.rpm` leave user
  data, as is normal on Linux.

## 11. Desktop behaviour

1. **Single instance** (`tauri-plugin-single-instance`): a second launch focuses the open window.
2. **Window state** (`tauri-plugin-window-state`): size, position, maximized; first start 1200×860, min 720×540.
3. **Title bar:** native (OS decorations). No custom title bar: it looks right on GNOME, KDE and Windows, keeps
   snapping and accessibility, and needs no design work. **No menu bar** (the app's controls are in the page;
   keyboard shortcuts already exist).
4. **Open a PDF:** the page's existing button (`<input type=file>` opens the native chooser in both web views) and
   drag and drop. The window sets `dragDropEnabled: false` so the page's own HTML drop zone gets the file (with
   Tauri's handler on, Windows never delivers HTML drop events). Same upload route as the web.
   **Linux since WebKitGTK 2.50:** no page gets dropped files any more (cure of CVE-2025-13947, https://webkit.org/b/271957). The shell listens to
   the same drop in GTK (`platform::on_files_dropped`) and keeps the paths; a page that is told of files and gets none asks `take_dropped_files` and
   adds them by token, like files opened from the file manager. An older WebKitGTK gives the page the files, and then nobody asks.
   The page has to prevent `dragenter` as well as `dragover`: a movement into another part of the page is told by `dragenter` alone, and if it was the last one, WebKit opens the
   file itself instead of telling the page. The shell refuses that ("Navigation away from the app refused"), and the drop is lost. `dragDropEnabled`
   stays false: Tauri's own handler would keep the whole drag from the page, also the sign "Drop to add it" (and on Windows every drop).
5. **Media keys:** v1 adds `navigator.mediaSession` in the frontend. Whether the web views pass it to the OS
   (SMTC on Windows, MPRIS on Linux) is UNVERIFIED; D-steps test it. If not, v1.x adds the `souvlaki` crate
   (MPRIS + SMTC from Rust). Not a v1 blocker.
6. **Closing:** if an export is running, a native dialog (Rust, `tauri-plugin-dialog`): "An export is running. It
   will continue the next time you open Lectrice." [Quit] [Cancel]. Quit = `pause_all` (reason system), stop
   read-ahead, exit. The next start resumes it (§3.4 step 4). No tray icon: background work doesn't need one, and
   tray support on Linux needs extra libraries and differs per desktop.
7. **Logging:** JSON lines (the core's `tracing` events) to `logs/lectrice.log`, daily files, 7 kept
   (`tracing-appender`). Same rule as the core: ids, counts, durations, errors; never book text, PDF bytes or audio.
   Level `info`, `RUST_LOG` overrides.
8. **Linux + NVIDIA:** WebKitGTK can show a blank window on some NVIDIA/Wayland setups. If D1 shows it on this
   laptop, `main()` sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` before any thread starts (only on Linux, only if the
   user hasn't set it; the one place that needs an `unsafe` block, with a comment). Otherwise nothing.

## 12. Packaging

### 12.1 Linux

| Format | For | Notes |
|---|---|---|
| `.rpm` | Fedora/openSUSE (this laptop) | depends on `webkit2gtk4.1`, `gstreamer1-plugins-good` (WAV decoding and `scaletempo` for playback speed without pitch change: the page plays WAV blobs through `<audio>`), recommends `ffmpeg-free` |
| `.deb` | Debian/Ubuntu | depends on `libwebkit2gtk-4.1-0`, `gstreamer1.0-plugins-good`, recommends `ffmpeg` |
| AppImage | any distro | carries WebKitGTK and, with `bundle.linux.appimage.bundleMediaFramework = true`, GStreamer (needed: the app plays audio). Tauri says this is fully supported only when built on Ubuntu, so release AppImages come from CI. ~90–120 MB (UNVERIFIED). Uses the system ffmpeg too |

- **WebKitGTK 4.1** (Tauri 2 needs the 4.1 API). Release builds on **Ubuntu 22.04** (glibc 2.35, WebKitGTK 4.1 in
  jammy-updates) so they run on older systems; local Fedora 44 builds are for testing here.
- No Flatpak or Snap in v1.
- Build tools on this laptop (user, needs sudo): `sudo dnf install webkit2gtk4.1-devel openssl-devel
  libappindicator-gtk3-devel librsvg2-devel libxdo-devel && sudo dnf group install c-development`
  (the Tauri prerequisites for Fedora). `rpmbuild` is already installed.

### 12.2 Windows

- **NSIS** `-setup.exe`, per-user install (no admin), `webviewInstallMode = downloadBootstrapper` (WebView2 is part
  of Windows 10/11; the bootstrapper fetches it only if missing). MSI only if someone asks (needs WiX, so a Windows
  runner).
- Contents: `lectrice.exe` (static sherpa/onnxruntime inside), `native/pdfium.dll`, `native/ffmpeg.exe`, licenses.
  Expected installer size 15–30 MB (UNVERIFIED).
- `x86_64-pc-windows-msvc` only.

## 13. Building and testing Windows

| Way | For | Limits |
|---|---|---|
| **Cross-build here:** `cargo tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc` | quick installers to try on the user's Windows PC | Tauri calls it "not tested as much"; NSIS only; needs `cargo-xwin`, `lld`, `llvm`, `clang`, `mingw64-nsis` + NSIS `Stubs`/`Plugins` copied in (Fedora's package lacks them), and xwin downloads the MSVC CRT + Windows SDK from Microsoft (that means accepting Microsoft's license) |
| **GitHub Actions `windows-latest`** | release builds, native `cargo test` of the desktop crates **and the core** on Windows | needs pushes to `main`/tags (allowed); free for public repos |
| **Wine here** (optional) | run `ffmpeg.exe` and the Tauri-free test binaries (`lectrice-desktop-infra`, core) | WebView2 under Wine isn't reliable: never a substitute for the real PC |
| **The user's Windows PC** | everything visible: install, SmartScreen, first run, play, export, save, uninstall | manual; checklist per step in the plan |

Recommendation: both cross-build (daily work) and CI (releases). Getting the installer to the Windows PC: a file
transfer, a USB stick or a LAN share (not a GitHub release: public releases are for real versions).

## 14. Updates and signing (later)

- **Auto-update:** later, with `tauri-plugin-updater` (its own signing key pair, separate from Windows code
  signing; on Linux only the AppImage can self-update). v1: About shows the version and links to GitHub Releases.
- **Windows code signing:** v1 unsigned, so SmartScreen shows "Windows protected your PC" → "More info" → "Run
  anyway". Later: apply to SignPath Foundation (free for open source, needs approval) or Azure Artifact Signing
  (paid; eligibility by country UNVERIFIED). Each release publishes `SHA256SUMS`.
- Linux: no signing needed; `SHA256SUMS` too.

## 15. Licensing

| Part | License | What we must do |
|---|---|---|
| Our code (this repo) | MIT OR Apache-2.0 | license files (done) |
| sherpa-onnx (Apache-2.0) with **espeak-ng (GPL-3.0)** statically linked, onnxruntime (MIT) | GPL-3.0 for the shipped binary as a whole | README note (done, same wording as the main repo); ship the licenses; our source is public; link the exact espeak-ng / sherpa-onnx sources in each release |
| PDFium (BSD-3-Clause + its third-party parts) | permissive | ship the `LICENSE` from the pdfium-binaries archive |
| FFmpeg, Windows only (LGPL-2.1-or-later; built `--disable-gpl --disable-nonfree`, no external libraries) | LGPL, separate program | ship `COPYING.LGPLv2.1` and the version + configure line; attach the exact source tarball and our build script to each GitHub Release |
| Tauri, plugins, Rust crates | MIT / Apache-2.0 (mostly) | a generated `THIRD-PARTY-LICENSES` file (e.g. `cargo about`) in the bundle and the About page |
| Frontend npm packages (React etc.) | MIT | included in the same generated file |
| Kokoro weights + voices | Apache-2.0 | the archive's `LICENSE` is kept in the model folder; About credits it |
| WebView2 runtime | Microsoft's | not redistributed (bootstrapper) |
| AAC encoding | patents may still apply in some countries (UNVERIFIED; not legal advice) | noted as a risk; Media Foundation (§8.3) is the escape hatch |

## 16. Design items (each: Opus brief with options → Fable builds the options HTML → **the user picks** → Fable builds the chosen one)

| # | Item | Notes for the brief |
|---|---|---|
| UX1 | **First run: choose and download the voice** | two bundles with size and a one-line note, "Not sure? Full quality.", progress (MB, %, speed, time left), pause/resume/cancel, failed/no-space/engine-failed states, "Import from file…". Start from Android file 01's copy, adapted to a wide window |
| UX2 | **Voice model settings** (where it lives in the desktop UI: the pill's "more" popover, or a small settings page) | installed bundles, which is active, switch, delete the unused one, download the other |
| UX3 | **Export done, on desktop** | M4B only; "Save as…" and "Show in folder"; "Saved to …" state; the Linux "ffmpeg missing" message with the copy-paste commands |
| UX4 | **About & licenses** | version, core version, credits, the license list, link to releases |

Not design items: the title bar and menus (native, §11.3), the quit-while-exporting dialog (native, §11.6), the file
dialogs (native). Everything that isn't a design item goes ahead without waiting for the user.

## 17. Risks

| Risk | Effect | Mitigation |
|---|---|---|
| WebKitGTK drops request bodies on custom schemes, or blocks CORS between `tauri://` and `lectrice://` | the bridge fails on Linux | D1 spike first; fallback (a) with a token (§4.2) |
| `cargo-xwin` can't link the `/MT` static sherpa-onnx libs or Tauri's static CRT setup | no cross-built Windows exe | shared sherpa-onnx DLLs (8 MB); else build Windows only on the CI runner |
| sherpa-onnx / onnxruntime with non-ASCII Windows paths (`C:\Users\Zoë\…`) | the model doesn't load | test on the Windows PC with such a folder; if it fails, report upstream and fall back to a short ASCII model folder |
| Windows Defender or the search indexer holding a file during the atomic rename | rare `StorageFailed` on save | test long sessions on the PC; if seen, a short retry in the core's atomic write (main repo) |
| Media keys not passed through by the web views | no hardware keys | `souvlaki` later (§11.5) |
| NVIDIA + Wayland blank window | unusable window on some Linux PCs | §11.8 |
| GitHub asset host ignores `Range` | a paused download restarts | acceptable (one file); measured in D4 |
| Minimal ffmpeg misses a component | export fails on Windows | the export tests run against the same-flag Linux build; fallback BtbN build |
| The frontend's dev server origin can't call the custom scheme | no hot reload in dev | `vite build --watch` dev loop (§5.2) |
| AppImage size and GStreamer bundling | big download | `.deb`/`.rpm` are the main Linux formats |
| AAC patents | legal question, not technical | §15 |

## 18. Open questions (with my default)

1. **Model download source:** the official sherpa-onnx archives (my default), or our own trimmed files on a main-repo
   release shared with Android? Default: official archives now; revisit if Android moves its files to the main repo.
2. **Folder/identifier name `app.lectrice.desktop`:** fixed forever after the first release. Default: yes.
3. **Separate library from the web server:** the desktop starts with an empty library. Default: yes, no migration.
4. **"Save as…" moves the export** out of app storage (like Android) rather than copying it. Default: move.
5. **Windows ffmpeg:** our own minimal build (default) or BtbN's ready build (bigger, no build step).
6. **Linux formats:** `.rpm` + `.deb` + AppImage (default), or fewer.
