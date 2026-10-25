# Lectrice Desktop: implementation plan (D0, 2026-10-24)

Spec: `2026-10-24-desktop-spec.md` (section numbers below point there). Order: **Linux works end to end first
(D1–D8), then Windows (W1–W5).** Each step's agent writes `docs/progress/<step>.md` (what changed, checks run,
anything UNVERIFIED that is now verified, open points).

## Rules for every step

- **Agents:** Opus writes all code, briefs and reviews. Fable only writes design code (options HTML, UI components,
  CSS) from an Opus brief. No other models.
- **Design items** (UX1–UX4, spec §16): Opus brief with 3–4 options → Fable builds the options HTML (local file in the
  main repo's `design/`, never a published Artifact; give an `xdg-open` path) → **the user picks** → Fable builds the
  chosen one → Opus wires the logic. Only these wait for the user; everything else goes ahead.
- **Two repos:** main-repo work happens on a local `feature/desktop` branch in `../lectrice` (never pushed); the
  desktop repo builds against it through `.cargo/config.toml` and `LECTRICE_MAIN_DIR=../lectrice` until the main
  repo is tagged (W5).
- **Checks, unless a step says otherwise** (from the repo root, `. ~/.cargo/env` first):
  `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; for
  frontend changes in the main repo: `npm run lint`, `npm test`, `npm run build` (both `--mode desktop` and the
  default), and the web app still works against `cargo run -p lectrice-api`.
- **Running the Linux build here** = `cargo tauri dev` (or `cargo tauri build --bundles rpm` and installing the
  `.rpm`), opening a real PDF from `~/Desktop`, playing a few sentences.
- No commits, no pushes, no tags unless the user says so (propose groups and messages first). No book text in any
  file. Downloads only from official sources (GitHub releases of the projects, ffmpeg.org, crates.io, npm) or a
  checksummed mirror. Every native download is pinned in `native/SHA256SUMS`.
- Keep the core OS-agnostic: a `cfg(target_os)` outside `crates/lectrice-desktop-infra/src/platform/` and the
  composition root is a review failure (the one exception is spec §8.4).

---

## Linux first

### D1 · Spike: the bridge on WebKitGTK (Opus)

- **Goal:** prove spec §4 option (c) before anything is built on it, or switch to the fallback.
- **User first (sudo, copy-paste):**
  `sudo dnf install webkit2gtk4.1-devel openssl-devel libappindicator-gtk3-devel librsvg2-devel libxdo-devel && sudo dnf group install c-development`
  and `cargo install tauri-cli --version =2.12.4 --locked` (the agent can run the cargo one).
- **Files:** root `Cargo.toml` (workspace), `Cargo.lock`, `src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/main.json,src/main.rs,src/bridge/}`,
  a throwaway test page `spike/index.html` (not the real frontend yet), `.cargo/config.toml` from the example.
- **Do:** register `lectrice` with `register_asynchronous_uri_scheme_protocol`; serve the real `lectrice-api`
  router (state built from fakes or a temp library + no engine is fine). From the page, with `fetch`:
  GET JSON, POST multipart (a 50 MB generated PDF-sized body), PUT JSON, DELETE, GET a binary WAV, an error
  response, and a CORS preflight. Also: a page served from the dev origin `http://localhost:5173` calling the
  scheme; `dragDropEnabled: false` + an HTML drop; the CSP string from §4.5; `<audio>` playing a blob WAV at 1.5×
  (GStreamer). Watch for the NVIDIA/Wayland blank window (§11.8).
- **Done when:** a written result per check in `docs/progress/D1.md`; bridge unit tests (spec §4.3 list) pass with
  the standard checks; a decision: keep (c), or switch to fallback (a) and say what changes in the plan.

### D2 · Main repo: the frontend's `platform` module and the ffmpeg fix (Opus)

- **Goal:** the one frontend can run inside the desktop app; the core is ready for Windows exports.
- **Files (main repo, `feature/desktop`):** `frontend/src/platform/{index.ts,web.ts,desktop.ts}`,
  `frontend/.env.desktop`, `frontend/src/config/env.ts`, `frontend/src/config/constants.ts` (formats from the
  platform), `frontend/package.json` (+ `@tauri-apps/api` pinned `2.12.4`, used only through dynamic import),
  `frontend/src/hooks/usePlayback.ts` (+ `navigator.mediaSession`), tests in `frontend/tests/`;
  `backend/crates/lectrice-infra/src/export/ffmpeg.rs` (`CREATE_NO_WINDOW` on Windows, spec §8.4);
  `CHANGELOG.md` `[Unreleased]`.
- **Done when:** the web build contains no `@tauri-apps` code (grep the `dist/` bundle); `--mode desktop` builds;
  the mediaSession handlers work in Chrome/Firefox on the web app; the standard checks pass in both
  `backend/` and `frontend/`; `cargo check --target x86_64-pc-windows-msvc -p lectrice-infra` is not required yet
  (W2 checks the Windows code path).

### D3 · Desktop app on Linux, with a local model folder (Opus)

- **Goal:** the full web feature set inside the desktop window on Linux.
- **Files:** `crates/lectrice-desktop-infra/` (`platform/{mod.rs,linux.rs}`: `DesktopPaths`, `NativeLibraries`,
  `FfmpegLocator`; `logging.rs`), `src-tauri/src/{composition/,bridge/,lifecycle.rs}`, `native/{fetch.sh,SHA256SUMS}`
  (pdfium linux-x64, sherpa-onnx linux-x64 static; spec §7), `scripts/build-frontend.sh` (spec §5.2),
  `tauri.conf.json` (identifier `app.lectrice.desktop`, resources, CSP, window, `staticVCRuntime: true` already),
  plugins single-instance + window-state + dialog + opener.
- **Do:** composition root as spec §3.4 (engine from `LECTRICE_DEV_MODEL_DIR` in debug builds); engine reload code
  path (used in D4); close handling (§11.6); logging (§11.7); folders (§10); `SHERPA_ONNX_ARCHIVE_DIR` build setup.
- **Done when:** standard checks; tests for `FfmpegLocator` (fake program that lists/doesn't list `aac`/`ipod`),
  `DesktopPaths` (folders created, Windows-style collision rule unit-tested with fake roots), composition with a
  temp folder and no engine; running here: open a PDF (button and drag and drop), read, chapters, speed, voices,
  reopen → position kept, export M4B with the system ffmpeg and find the file in `library/`; the log has no text
  from the book (check with a `grep` in the shell; never write book text into a file or a report).

### D4 · Model download and first-run commands (Opus)

- **Goal:** a fresh install gets its voice without a terminal.
- **Files:** `crates/lectrice-desktop-infra/src/models/{manifest.json,manifest.rs,installer.rs,source.rs,unpack.rs,space.rs}`,
  `src-tauri/src/commands/{model.rs,app_info.rs}`, the `model-download` event, capability entries.
- **Do:** spec §9 in full (state machine, Range resume, streaming SHA-256, safe unpack of only the listed entries,
  `installed.json` last, import from file, engine activation + reload, error names). Check whether GitHub's asset
  host honours `Range` and record it.
- **Done when:** standard checks; installer tests with a local fake `ModelSource` (resume after a cut, 200 instead
  of 206, wrong hash once then right, wrong hash twice, a `..` entry, a symlink entry, no space, cancel deletes
  `.download/`); one real download of the **int8** bundle (132 MB) here, pause + resume once, engine loads, a
  sentence plays. (The fp32 bundle is already on disk; the user can try it later.)

### D5 · Design items UX1–UX4 (Opus brief → Fable options → user → Fable build)

Runs **in parallel** with D3/D4; only the "user picks" moments wait.

- **D5a (Opus):** one brief per item (spec §16), with verified facts: the command shapes from D4/D6, the states and
  copy, the existing tokens (`frontend/src/styles/tokens.css`), the pill/popover pattern (option D). Files:
  `../lectrice/docs/2026-10-24-desktop-ux-brief.md`.
- **D5b (Fable):** `../lectrice/design/2026-10-24-desktop-options.html`: 3–4 structurally different options per item,
  interactive where behaviour matters, realistic states (downloading, paused, failed, no space; saved / not saved;
  ffmpeg missing), light and dark.
- **D5c (user):** picks per item.
- **D5d (Fable):** builds the chosen components in `frontend/src/components/…` (+ CSS modules) against the
  platform module's interface; **D5e (Opus):** hooks and wiring (`useModelSetup`, `useExportSave`, first-run gate in
  `App.tsx`).
- **Done when:** frontend checks; screenshots of each state in `../lectrice/design/screens/desktop-*.png`; running
  here, a fresh data folder walks through UX1 to a playing voice.

### D6 · Export on desktop (Opus)

- **Files:** `src-tauri/src/commands/export.rs` (`export_save_as`, `export_reveal`, `open_link`), UX3 wiring.
- **Done when:** standard checks; tests for the move (same disk rename, other-disk copy + delete, target exists,
  cancelled dialog) with a temp folder; running here: export a chapter range, Save as… to `~/Music`, the panel shows
  "Saved", Show in folder works; with `ffmpeg` hidden from `PATH`, the panel shows the install message.

### D7 · Linux packages and licenses (Opus)

- **Files:** `tauri.conf.json` bundle sections (rpm/deb dependencies and recommends, AppImage
  `bundleMediaFramework`), `scripts/licenses.sh` (generated `THIRD-PARTY-LICENSES.html` from `cargo about` + the
  frontend's npm licenses), `licenses/` (FFmpeg, PDFium, espeak-ng, Kokoro notes), About (UX4) wiring.
- **Done when:** `cargo tauri build --bundles rpm,deb,appimage` succeeds here; **user check:** install the `.rpm`,
  start Lectrice from the app menu, open a PDF, play, quit during an export and see it continue on the next start;
  `rpm -e` leaves the data folder. Sizes of each bundle recorded in `D7.md`. (Release AppImages come from CI, W4.)

### D8 · Review and Linux end-to-end test (Opus review, Fable frontend review)

- A fresh Opus reviewer (not the authors) reads the desktop repo diff and the main-repo `feature/desktop` diff
  against the rules (architecture, `cfg` placement, errors, logging, no speculative code); Fable reviews the
  frontend diff against `CLAUDE_FRONTEND_RULES.md`. Fixes by Opus (Fable for CSS).
- End-to-end on Linux with all five test books (no text copied anywhere): import, read, export one full book M4B,
  check chapters in the M4B (`ffprobe -show_chapters`), 1 h listening session without gaps. `docs/progress/D8.md`.

---

## Then Windows

### W1 · Our minimal FFmpeg (Opus)

- **Files:** `native/ffmpeg/{build-linux-test.sh,build-windows.sh,VERSION,configure-flags.txt}`, `native/SHA256SUMS`
  (+ the FFmpeg release tarball and its `.asc`; the release key fingerprint written in `VERSION`).
- **Do:** spec §8.2. Build the same flags natively for Linux (with ffprobe enabled for the tests) and run the main
  repo's ignored export tests against it (`cargo test -p lectrice-infra --test export_ffmpeg -- --ignored` with the
  test's ffmpeg path pointed at it). Then cross-build `ffmpeg.exe` with `mingw64-gcc` (user: `sudo dnf install
  mingw64-gcc mingw64-winpthreads-static`).
- **Done when:** export tests pass with the minimal Linux build; `ffmpeg.exe` exists, its size and SHA-256 are in
  `W1.md`; optional: `wine ffmpeg.exe -encoders` lists `aac` (only if the user agrees to install Wine).

### W2 · Cross-built Windows installer (Opus)

- **User first:** `sudo dnf install clang lld llvm mingw64-nsis`, then the NSIS `Stubs`/`Plugins` copy described
  in Tauri's Windows guide (official `nsis-3.x.zip`, checksum checked); the agent runs
  `rustup target add x86_64-pc-windows-msvc` and `cargo install --locked cargo-xwin --version =0.23.1`. xwin downloads
  the MSVC CRT and Windows SDK from Microsoft (accepting Microsoft's license: ask the user first).
- **Files:** `crates/lectrice-desktop-infra/src/platform/windows.rs`, `native/fetch.sh` (+ pdfium win-x64,
  sherpa-onnx win-x64 static MT), `tauri.conf.json` Windows bundle (NSIS per-user, `downloadBootstrapper`,
  resources `native/pdfium.dll`, `native/ffmpeg.exe`).
- **Do:** `cargo tauri build --runner cargo-xwin --target x86_64-pc-windows-msvc`. If static sherpa won't link,
  switch to the shared DLLs (spec §7) and record why.
- **Done when:** the installer builds here; `cargo xwin check`/`clippy` for the Windows target are clean; optional
  Wine run of the `lectrice-desktop-infra` tests.

### W3 · Test round on the user's Windows PC (user, guided by Opus)

- Copy `target/x86_64-pc-windows-msvc/release/bundle/nsis/*-setup.exe` to the PC (RustDesk file transfer, USB or a
  LAN share).
- Checklist (the user ticks and reports; Opus writes `W3.md` and fixes in a follow-up step):
  1. Install: SmartScreen "More info → Run anyway"; installs without admin; Start menu entry.
  2. First run: choose Smaller (int8), download, pause/resume once, voice ready.
  3. Open a PDF with the button and by drag and drop; read; chapters; speed 1.5×; change voice.
  4. Close and reopen: position kept; second launch focuses the first window.
  5. Export a chapter range as M4B: no console window flashes; Save as… to Music; Show in folder; play it in a
     player that shows chapters.
  6. Quit during an export → it continues after reopening.
  7. Media keys on the keyboard (note whether they work).
  8. A user folder with a non-ASCII name, if available (or a model folder moved there): does the model load?
  9. Uninstall: the "delete app data" choice works.

### W4 · CI on GitHub Actions (Opus)

- **Desktop repo:** `.github/workflows/ci.yml` (on push to `main`: fmt, clippy, tests on `ubuntu-22.04` and
  `windows-latest`), `.github/workflows/release.yml` (on tag `v*`: build `.deb`/`.rpm`/AppImage on Ubuntu 22.04 and
  the NSIS installer natively on Windows, `SHA256SUMS`, the FFmpeg source tarball + build script, a draft GitHub
  Release). Actions pinned by commit SHA.
- **Main repo:** `.github/workflows/ci.yml` running the core tests on `ubuntu-latest` and `windows-latest` (the
  desktop repo can't run a git dependency's tests).
- **Done when:** both workflows pass on a push the user approves; the draft release's installers match local ones
  in size (± a few %).

### W5 · First release (Opus prepares, user approves each commit/tag/push)

- Main repo: merge `feature/desktop` into `main`, CHANGELOG `0.3.0` (frontend platform module, mediaSession,
  `CREATE_NO_WINDOW`), tag `v0.3.0`, push `main` + tag.
- Desktop repo: pin `tag = "v0.3.0"` (remove the local override, `cargo update -p …`, the frontend script follows
  `Cargo.lock`), `CHANGELOG.md` "0.1.0 · Core + UI: v0.3.0", tag `v0.1.0`, push `main` + tag; the release workflow
  publishes the draft; the user publishes it.
- **Done when:** a clean clone of the desktop repo with no override builds on both runners; the user installed the
  released files on Fedora and Windows.

## Later (not planned in detail)

Auto-update (`tauri-plugin-updater`), Windows code signing (SignPath Foundation), media keys via `souvlaki` if W3
shows they don't work, file associations / "Open with Lectrice", a storage screen (the core already has
`GetStorageUsage`; it needs a route), GPU speech, macOS.
