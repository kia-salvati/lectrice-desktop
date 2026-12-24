# Linux release files

`.github/workflows/linux-release.yml` builds the AppImage, `.deb` and `.rpm` on Ubuntu 22.04. A build on Fedora 44 needs glibc 2.43 and
doesn't start on older systems; one on Ubuntu 22.04 runs from glibc 2.35 on. The workflow makes files to test and never publishes them.

## What the workflow does
1. Starts an Ubuntu 22.04 container and installs the build tools at fixed versions (`scripts/setup-linux-builder.sh`).
2. Checks that the app's version, the core's tag in `Cargo.toml`, the commit in `Cargo.lock`, the page and (on a tag) the tag agree
   (`scripts/check-release-pins.sh`).
3. Builds the PDF worker, the app and the packages (`scripts/build-release.sh`, `--locked`). The script measures which glibc the programs
   need and writes it into the `.deb` and `.rpm`.
4. Looks into the packages: nothing may need more than glibc 2.35, and the PDF worker must be of the app's version
   (`scripts/check-linux-packages.sh`). Writes `SHA256SUMS` and keeps everything as the artifact `lectrice-linux-x64`.
5. In clean Ubuntu 22.04 and 24.04, Debian 12 and 13, Fedora 43 and 44: starts the AppImage with only a desktop's basic libraries, then
   installs the `.deb` or `.rpm` and starts that (`scripts/test-linux-packages.sh`). Each start gets an invented PDF and passes when the
   book is in the library, so the window, the page, the core, the PDF worker and PDFium all worked.

It runs on every version tag, and by hand under Actions → "Linux release files" → "Run workflow", which GitHub shows once the file is on `main`.

`scripts/smoke-test.sh <program>` and `scripts/check-linux-packages.sh <folder> <version>` also run on a laptop.

**Not covered:** sound, a real graphics card, Wayland, file dialogs, the voice model, mounting the AppImage (it unpacks itself in a
container), notifications and the hold on sleep.

## Why a container
GitHub removes its Ubuntu 22.04 machines on 17 April 2027, with days of planned failures from 23 March
([announcement](https://github.com/actions/runner-images/issues/14254)). The container runs on the `ubuntu-24.04` machine.

## What is checked when it is fetched
| What | How |
|---|---|
| Actions, container images | commit hash, image digest |
| Ubuntu packages | Ubuntu's signatures; the versions are the newest of that day |
| Node, rustup | SHA-256 their projects publish |
| Rust, crates, npm packages | rustup's manifest, `Cargo.lock`, `package-lock.json` |
| sherpa-onnx, PDFium | `native/SHA256SUMS` |
| Tauri's AppImage tools, the AppImage's start program | SHA-256 in `scripts/build-release.sh` |

- **The start program (`type2-runtime`)** exists only under a moving address. On 2026-12-23 GitHub's own digest for it was the pinned one.
  When a newer one is uploaded the build stops: compare the new digest with the one GitHub shows for the file, read what changed, set the new
  values in `build-release.sh`, and test an AppImage.
- **The program that packs the AppImage (`linuxdeploy-plugin-appimage`)** has no checksum from its makers. A copy of it is inside `linuxdeploy`, which is checked against GitHub's own digest, so the
  build takes that one and gives Tauri a folder of tools of its own. Its `appimagetool` and `mksquashfs` are byte for byte those of the separate file used up to test round 14, and a trial packed the same files.

## What Ubuntu 22.04 offers, and what the app needs
Read from the program of test round 14 and Ubuntu's package lists (2026-12-23).

| | Needed | Ubuntu 22.04 |
|---|---|---|
| WebKitGTK 4.1 | 2.42 (`webkit_cookie_manager_get_all_cookies`) | 2.50.4 with updates, 2.36 without: the `.deb` asks for 2.42 |
| GTK 3 | 3.24 (functions up to 3.22) | 3.24.33 |
| GLib | 2.70 (functions up to 2.64) | 2.72.4 |
| libsoup 3 | 3.0 | 3.0.7 |
| GStreamer plugins for the AppImage | 13 | all there (1.20) |
| D-Bus services | none is required; the code speaks D-Bus itself | |
| sherpa-onnx, onnxruntime | glibc 2.16, libstdc++ of GCC 11 | glibc 2.35, libstdc++ of GCC 12 |
| PDFium | glibc 2.16, no libstdc++ | |

**The AppImage's web engine is older.** It carries Ubuntu 22.04's WebKitGTK, which Ubuntu last updated in January 2026; Ubuntu 24.04 has 2.52.6
from November. Security fixes since then are missing. The `.deb` and `.rpm` use the system's engine, so the README recommends them.

## Release checklist
Nothing is pushed or tagged without the user's OK. Only `main` and version tags are pushed.

**Done on 2026-12-24, on `feature/quality-of-life` in all three repos:** the version numbers (core and page 0.5.0, desktop 0.3.0, Android 0.2.0 with `versionCode` 2), also of
our own crates in the lock files; changelogs, readmes and draft notes in `docs/releases/`; the license lists.

Tried on 2026-12-24 with a pretend tag v0.5.0 in a local copy and no network: the steps for the pins below give a state that `check-release-pins.sh` accepts for `v0.3.0` and
refuses for `v0.2.0`.

**Before**
- [ ] The test round has no open release fault; the security review is done.
- [ ] The core's unpushed history has no book words (`e9ce407`, taken out in `b69611e`), and no private file (NPU, QNN, security reports) is in a commit.
- [ ] `feature/quality-of-life` is merged into `main` in all three repos.

**1. Core (`lectrice`) v0.5.0**
- [ ] In all three repos the part "From the test on a real Windows PC" of `CHANGELOG.md` and of `docs/releases/` is filled in.
- [ ] `CHANGELOG.md`: the date in place of "not released yet".
- [ ] Tests, then `git push origin main v0.5.0`. The apps can't be built from the pin before this tag is on GitHub.

**2. Desktop (`lectrice-desktop`) v0.3.0.** Until this is done `scripts/check-release-pins.sh` refuses the state, as it should.
- [ ] `Cargo.toml`: the six core crates from `tag = "v0.4.0"` to `tag = "v0.5.0"`. `CHANGELOG.md`: the date.
- [ ] Move `.cargo/config.toml` away and run `cargo update --workspace`. (With `-p` it fails: the lock file has our crates without a source.) `git diff Cargo.lock` must show six
      new `source` lines and nothing else.
- [ ] Commit, then `scripts/check-release-pins.sh` must pass, and the tests.
- [ ] Push `main` **without the tag** and run the workflow by hand. It must be green on all six systems.
- [ ] Windows installer from the same commit on the laptop: `scripts/build-windows.sh`, also without `.cargo/config.toml`.
- [ ] Download the artifact and test those files (below). Then tag that commit and push the tag. The tag starts the workflow once more, as a
      check; publish the files that were tested.
- [ ] GitHub pre-release with `docs/releases/v0.3.0.md`, the three Linux files, the Windows installer, FFmpeg's source and build scripts, and one `SHA256SUMS` over all
      (its lines also go into the notes).

**3. Android (`lectrice-android`) v0.2.0**
- [ ] `rust/lectrice-ffi/Cargo.toml`: the five core crates from `tag = "v0.4.0"` to `tag = "v0.5.0"`. `CHANGELOG.md`: the date.
- [ ] Move `.cargo/config.toml` away and run `cargo update --workspace`: five new `source` lines in `Cargo.lock` and nothing else. `node scripts/licenses.mjs` must change nothing.
- [ ] The tests of `core:model` now read `shared-cases/` in `../lectrice`: that checkout must be at v0.5.0.
- [ ] Signed APK on the laptop (`:app:assembleRelease` runs both checks of the APK), test, push `main` and the tag, pre-release with `docs/releases/v0.2.0.md` and `SHA256SUMS`.
- [ ] In the main Android checkout the private NPU changes are uncommitted: build and commit in a clean worktree.

**Who tests what**
- The workflow: starting and reading a PDF on six systems.
- The black-box tester (laptop): AppImage and `.rpm` from the artifact, with sound, export, a voice download, and updating over v0.2.0 with a library.
- The user: the AppImage or `.rpm` on the real desktop with speakers, the Windows installer on the PC (`WINDOWS-TEST.md`), the APK on a phone.
- Somebody with Ubuntu or Debian on a real computer, or a virtual machine: the `.deb` with sound and the file dialog. Nobody has done this yet.
