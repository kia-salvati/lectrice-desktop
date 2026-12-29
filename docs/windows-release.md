# Windows release file

`.github/workflows/windows-release.yml` builds the installer on a GitHub Windows machine with Microsoft's compiler and tries it on Windows Server 2022 and 2025. It runs on every version tag, and by hand
under Actions → "Windows release files" → "Run workflow". It publishes nothing. With a version in the field "published" it builds nothing and tries that published installer instead.

`scripts/build-windows.sh` still makes the installer on Linux, as every version up to 0.3.1 was made.

## What the workflow does
1. Builds our own `ffmpeg.exe` in a Fedora container with exactly the compiler that made the file pinned in `native/SHA256SUMS`, and compares the two (`scripts/setup-ffmpeg-builder.sh`,
   `native/ffmpeg/build-windows.sh`). It is the same file, byte for byte.
2. Installs Node, Rust and Tauri's command line at the versions of the Linux build (`scripts/setup-windows-builder.sh`), and checks that version, core, page and tag agree (`scripts/check-release-pins.sh`).
3. Builds the PDF worker, the voice program, the app and the installer (`scripts/build-windows-msvc.sh`).
4. Looks into the installer (`scripts/check-windows-installer.mjs`): version, licenses, FFmpeg and PDFium byte for byte, and programs that need no DLL that Windows lacks. It compares it with the published one.
   Between two installers of the same version only our own three programs, and what NSIS adds (the uninstaller, its plugins), may differ.
5. On each system, as a new user without administrator rights (`scripts/test-windows-installer.ps1`):
   - installs without questions, looks at the files, the versions, the Start menu and "Open with", and that the app that opens PDFs is still the same,
   - opens an invented PDF and listens (below), closes the window, and looks that no process stays,
   - uninstalls: program, Start menu and "Open with" are gone, and every file of the library, the settings and the voice is unchanged,
   - installs the newest published version that is older, reads with it, installs the new one over it, compares every file again, and reads again,
   - ends the voice program and the app while a book is read (below), and installs over the running app: the voice program has to be the new one afterwards,
   - breaks the app in six ways (a silent clip, no `pdfium.dll`, no PDF worker, no voice program, one of another build, half a voice file). The test has to notice each. With a broken voice the app has to stay
     open, and its log has to name the reason,
   - uninstalls while the app runs.

## How it listens
`scripts/smoke-test.ps1` presses the space bar 5 s after the book was opened and passes when all three hold:
1. The core made a clip for the first sentence, and it isn't silent.
2. The page's sound element moves on within 1 s after the key. The test looks through the web view's debugging port, which only the test opens, with a variable of the web view; the app isn't changed for it.
3. The loudspeaker gets sound within 1 s after the key, measured at Windows' own mixer. Before the key it has to be silent.

It also looks that the voice runs in its own program and that its command line says nothing but the app's number, and prints the memory of both programs and how often the web view asked for permission before
a sound (`OPTIONS`).

Measured on 2026-12-25 in five runs, with the published 0.3.1 and with own builds: the voice came to the loudspeaker 221 to 315 ms after the key. The very first Play on a new machine can take longer:
837 to 911 ms on Server 2025 every time, 658 ms once on Server 2022. The page's sound itself starts later there; why isn't known. That is close to the limit of 1 s, so a run can be red by chance.

GitHub's machines have no sound device. A remote desktop session has one that belongs to Windows, so the machine connects to itself with FreeRDP (from MSYS2, signed packages) and the test runs in that
session (`scripts/run-in-remote-session.ps1`). No driver of somebody else is needed: VB-CABLE has terms that somebody must accept, and the free Virtual Audio Driver isn't signed by Microsoft.

## When the voice program ends
`scripts/test-windows-voice.ps1` reads an invented book of 120 sentences aloud. **It hasn't run yet:** it was only read and checked for errors on Linux.
- It ends `lectrice-voice.exe` twice in the middle of the work. A new one has to come, every sentence has to get its clip, and the page's sound may stand still for 15 s at most.
- It ends `lectrice.exe`. The voice program has to be gone within 5 s. On Windows one thread of that program looks after this, so this trial is the most important one.
- It closes the window in the middle of a very long sentence. That may take 5 s.

These trials run for versions from 0.4.0 on; the versions before had the voice in the app.

## What is checked when it is fetched
| What | How |
|---|---|
| Actions, the container image | commit hash, image digest |
| Fedora's packages | Fedora's signatures; the compiler from Fedora's build archive: SHA-256 |
| FFmpeg's source | SHA-256 and signature |
| Node, NSIS and Tauri's plugin for it, sherpa-onnx, PDFium, the published installer | SHA-256 |
| Rust, crates, npm packages | rustup's manifest, `Cargo.lock`, `package-lock.json` |
| The voice for the listening test | SHA-256 in the app's list of models |
| Microsoft's compiler and SDK | none: the ones on GitHub's machine that day |

## Not covered
- A normal Windows 10 or 11. The machines run Windows Server, which has the same base as Windows 10 (Server 2022) and 11 (Server 2025).
- How the voice sounds, a real loudspeaker or headphones, the media keys, file dialogs, the download of a voice in the app, an export, the phone helper and the firewall.
- The warning Windows shows for programs that nobody signed, and what virus scanners say.
- A computer without the WebView2 runtime. The machines have it.

## When it is red
- **FFmpeg:** when Fedora drops the pinned `mingw64` packages, take them from its build archive as `setup-ffmpeg-builder.sh` does for the compiler. Pin another `ffmpeg.exe` only on purpose.
- **"Tauri took other installer tools":** a new version of Tauri's command line wants another NSIS. Set the new addresses and checksums in `build-windows-msvc.sh`.
- **A trial:** the artifact `evidence-…` has Lectrice's log, the list of processes and a picture of the screen.
- **Before a release:** `scripts/fetch-release-files.sh <run id> <new folder>` fetches the installer and ties it to its run, commit and checksum ([checklist](linux-release.md#release-checklist)). A published installer can't be exchanged: a fault found later needs a new version.
- **After a release:** in the workflow, move `NEWEST_VERSION` and `NEWEST_SHA256` to `BEFORE_…`, and set `NEWEST_…` to the version just published.
