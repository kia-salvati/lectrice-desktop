# Lectrice for desktop

The Windows + Linux app for Lectrice (Tauri 2). The main project, its decisions and its rules live in the sibling
repo `../lectrice` (GitHub: kia-salvati/lectrice). **Read `../lectrice/CLAUDE.md` and `../lectrice/docs/HANDOFF.md`
first**; their rules, agent workflow and "how the user likes to work" apply here too.

## Key documents
- `docs/2026-10-24-desktop-spec.md`: the design (architecture, the UI↔core bridge, per-OS adapters, packaging,
  licenses, risks, open questions).
- `docs/2026-10-24-desktop-plan.md`: build steps D1–D8 (Linux), W1–W5 (Windows).
- `docs/progress/<step>.md`: one report per step.
- Main repo: `docs/2026-10-21-design-spec.md` (the HTTP contract the UI uses), `docs/2026-10-23-android-spec.md` §3
  (how two repos share the core), `docs/android-logic/01-first-run-and-model-download.md` (model download logic).

## Decisions (user, 2026-10-24)
- Tauri 2, **Windows + Linux** (no macOS yet). One app for both systems.
- **Clean architecture:** the shared core stays OS-agnostic. Per-OS differences (library loading for pdfium and
  sherpa-onnx, data/cache/model folders, the ffmpeg location, installers) live only in adapters
  (`crates/lectrice-desktop-infra/src/platform/`) and the composition root (`src-tauri/src/composition/`). Services
  never know where or how the work is done.
- **Export: M4B only**, through the core's `AudioExporter` port (`FfmpegExporter`). Linux: the system ffmpeg
  (detected; a clear message when missing). Windows: a bundled, checksum-verified LGPL ffmpeg.
- **One shared core, never forked:** depend on `lectrice-domain`, `-app`, `-infra` (and `lectrice-api`, the web
  layer) from kia-salvati/lectrice via Cargo git dependencies pinned to release tags. Local side-by-side work uses
  the gitignored `.cargo/config.toml` (copy `.cargo/config.toml.example`) and `LECTRICE_MAIN_DIR=../lectrice` for
  the frontend. Core or frontend changes go to the main repo first, as a new version.
- **One frontend:** the main repo's `frontend/`, built at the commit `Cargo.lock` pins.
- The user has a **Windows PC for testing**: Windows installers are cross-built here where possible and copied over;
  the user runs the checklist and reports back.
- Releases: installers on GitHub Releases (built by GitHub Actions), with `SHA256SUMS`.

## Rules
- **Public repo:** no text from the user's copyrighted books (`~/Desktop/*.pdf`) in any tracked file: no samples,
  fixtures or quotes. Book-derived test data stays in the gitignored `test-data/`.
- **Git:** author `kia <limsclaude@gmail.com>` (repo-local config). Remote `origin` =
  `personal:kia-salvati/lectrice-desktop.git` (SSH alias `personal` in `~/.ssh/config`, key `~/.ssh/github`).
  **Push only `main` and version tags** (`git push origin main vX.Y.Z`); feature and release branches stay local.
  Commit only when the user asks; propose groups and messages first; no Co-Authored-By trailer.
- **License:** MIT OR Apache-2.0 for our code. Builds with sherpa-onnx 1.13.x contain GPL-3.0 espeak-ng (README note);
  FFmpeg on Windows is LGPL (ship its license, publish its source with each release).
- **Agents:** the main session orchestrates. **Opus** does research, specs, all code, reviews, and all UI/UX
  thinking (options, briefs). **Fable** only writes design code (options HTML, UI components, CSS) from an Opus
  brief, and doesn't research or decide UX. No other models. For every design item: Opus brief with options →
  Fable builds the options HTML (local file in `../lectrice/design/`, never a published Artifact) → **the user
  picks** → Fable builds the chosen one. Everything else goes ahead without waiting for the user.
- **Downloads:** official sources only (the projects' GitHub releases, ffmpeg.org, crates.io, npm). If an official
  download fails, a mirror is OK **only when the files can be checked against a checksum**. Every native file is
  pinned in `native/SHA256SUMS`. Google hosts are blocked on this network.
- Coding rules: `../lectrice/rules/` (universal parts only; see `../lectrice/CLAUDE.md` "Coding rules").
  `unsafe_code = "forbid"`; clippy clean with `-D warnings`; `cargo fmt`.
- Logging: ids, counts, durations, writes and errors only; never book text, PDF bytes or audio.
- No `cfg(target_os)` outside `crates/lectrice-desktop-infra/src/platform/` and the composition root.
