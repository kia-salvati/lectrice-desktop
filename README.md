# Lectrice for desktop

The Windows and Linux app for [Lectrice](https://github.com/kia-salvati/lectrice), a free, fully local reader that
cleans PDFs into a reading view and reads them aloud with the Kokoro voice.

- **App:** [Tauri 2](https://v2.tauri.app/) (Rust + the system web view: WebView2 on Windows, WebKitGTK on Linux).
- **Core:** the shared Rust core from the main Lectrice repo (`lectrice-domain`, `lectrice-app`, `lectrice-infra`,
  `lectrice-link`) and its HTTP layer (`lectrice-api`), used as Cargo git dependencies pinned to release tags. Nothing is forked.
- **UI:** the web UI from the main repo's `frontend/`, built at the same tag.
- Everything runs on your computer. The only download is the voice model, once.

Status: beta (v0.2.0, core v0.4.0). Installers are on the [releases page](https://github.com/kia-salvati/lectrice-desktop/releases).
Design notes: `docs/2026-10-24-desktop-spec.md` and `docs/2026-10-24-desktop-plan.md`.

## Opening PDFs from the file manager

The installed app is offered under "Open with" for PDFs, one or several at once. It never makes itself the app that opens
PDFs by default; you can choose that yourself in your system. Uninstalling removes the entries.

The AppImage isn't installed, so your system doesn't know it. If you added it to your menu (with AppImageLauncher, for
example), pick it once under "Open with" → "Other application". From a terminal, give it full paths:
`./Lectrice_….AppImage ~/Books/book.pdf`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT),
at your option.

**Note on builds:** sherpa-onnx 1.13.x statically links espeak-ng, which is GPL-3.0. The source in this repository
is MIT/Apache-2.0, but the compiled app includes espeak-ng, so distributing the installers is subject to GPL-3.0.
Other third-party parts: onnxruntime (MIT), PDFium (BSD-3-Clause and others), Tauri (MIT or Apache-2.0), the Kokoro
model weights (Apache-2.0, downloaded on first run), and on Windows an FFmpeg build (LGPL-2.1-or-later) that runs as a
separate program. The installers carry every license text; the FFmpeg source and build script are linked from each
release.
