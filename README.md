# Lectrice for desktop

The Windows and Linux app of [Lectrice](https://github.com/kia-salvati/lectrice), a free reader that reads PDFs aloud on your own computer. It cleans a PDF
into a calm reading view and reads it with a natural voice (Kokoro). No account and no cloud: nothing leaves your computer, unless you let it help your
phone: then the speech for the phone's sentences goes back to the phone, inside your own network. The only download is the voice, once.

Status: beta (v0.4.0, core v0.6.0). Installers are on the [releases page](https://github.com/kia-salvati/lectrice-desktop/releases); what changed is in
[CHANGELOG.md](CHANGELOG.md). Pictures of the app: [main repository](https://github.com/kia-salvati/lectrice#readme).

## What it does
- **Clean reading view:** page headers, page numbers and reference lists go; text, headings, pictures, tables, code and footnotes stay, in reading order.
- **Reads aloud** in 28 English voices from 0.75× to 2×, with a sleep timer. The computer stays awake while you listen, if it is plugged in.
- **Chapters, search, bookmarks,** and any page as the PDF shows it.
- **Audiobooks:** a whole book as one M4B file with chapters.
- **Backup** of places, bookmarks with their notes, and settings, also to and from the Android app. The file shows which books you read, and your notes.
- **Helps your phone:** pair [Lectrice for Android](https://github.com/kia-salvati/lectrice-android), and the computer makes its speech, inside your own Wi-Fi. Off until you turn it on.

Three voice models to choose from: Fast (140 MB, recommended), Small (140 MB) and Full quality (350 MB).
**Full quality can't be downloaded in v0.3.0 and older;** please update to v0.3.1.

## Which systems

**Windows** 10 and 11, 64-bit. The installer isn't signed yet, so Windows may warn: More info → Run anyway.

**Linux:** 64-bit PCs (x86-64) with glibc 2.35 or newer. This holds for the Linux files from v0.3.0 on; those of v0.2.0 need a much newer system.

| File | For |
|---|---|
| `.deb` | Ubuntu 22.04 and newer (with its updates installed), Debian 12 and newer |
| `.rpm` | Fedora 43 and newer |
| `.AppImage` | the systems above and others of that age, such as openSUSE or Arch |

Every release build is started on Ubuntu 22.04 and 24.04, Debian 12 and 13, and Fedora 43 and 44. Take the `.deb` or `.rpm` if your system
can use it: they use the web engine your system keeps up to date, while the AppImage carries its own, older one. Making audiobook files
needs `ffmpeg` installed.

## Opening PDFs from the file manager

The installed app is offered under "Open with" for PDFs, one or several at once. It never makes itself the app that opens
PDFs by default; you can choose that yourself in your system. Uninstalling removes the entries.

The AppImage isn't installed, so your system doesn't know it. If you added it to your menu (with AppImageLauncher, for
example), pick it once under "Open with" → "Other application". From a terminal:
`./Lectrice_….AppImage ~/Books/book.pdf`.

## How it is made
- **App:** [Tauri 2](https://v2.tauri.app/) (Rust + the system web view: WebView2 on Windows, WebKitGTK on Linux).
- **Core:** the shared Rust core from the main Lectrice repo and its HTTP layer, used as Cargo git dependencies pinned to the commit of a core release. Nothing is forked.
- **PDF worker:** `lectrice-pdf-worker`, a small program beside the app that reads the PDFs, with limits on time and memory.
- **Voice program:** `lectrice-voice`, a program beside the app that makes the sound. When it breaks, the app and your place stay, and it is started again.
- **UI:** the web UI from the main repo's `frontend/`, built at the same tag.

## Building it
On Linux with Rust 1.92 or newer, Node.js 22 or newer, `cargo install tauri-cli --locked` and the packages that `scripts/setup-linux-builder.sh` lists:

```bash
native/fetch.sh linux-x64     # sherpa-onnx and PDFium, checked against native/SHA256SUMS
scripts/build-release.sh      # .deb, .rpm and AppImage under target/release/bundle/
cargo test --workspace         # the whole workspace: some tests start the programs of other packages
```

A build made on a new system runs only on systems as new as that; the release files are made on Ubuntu 22.04 by
`.github/workflows/linux-release.yml` ([docs/linux-release.md](docs/linux-release.md)). The Windows installer of a release is made on a
Windows machine there, too ([docs/windows-release.md](docs/windows-release.md)); `scripts/build-windows.sh` makes one on Linux.
To work on the core or the page at the same time, copy `.cargo/config.toml.example` to `.cargo/config.toml` and set `LECTRICE_MAIN_DIR`.

Design notes: `docs/2026-10-24-desktop-spec.md`.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT),
at your option.

**Note on builds:** sherpa-onnx 1.13.x statically links espeak-ng, which is GPL-3.0. The source in this repository
is MIT/Apache-2.0, but the voice program that comes with the app includes espeak-ng, so distributing the installers is subject to GPL-3.0.
Other third-party parts: onnxruntime (MIT), PDFium (BSD-3-Clause and others), Tauri (MIT or Apache-2.0), the Kokoro
model weights (Apache-2.0, downloaded on first run), and on Windows an FFmpeg build (LGPL-2.1-or-later) that runs as a
separate program. The installers carry every license text; the FFmpeg source and build script are linked from each
release.
