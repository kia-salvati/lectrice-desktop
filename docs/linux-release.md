# Linux release files

`.github/workflows/linux-release.yml` builds the AppImage, `.deb` and `.rpm` on Ubuntu 22.04. A build on Fedora 44 needs glibc 2.43 and
doesn't start on older systems; one on Ubuntu 22.04 runs from glibc 2.35 on. The workflow makes files to test and never publishes them.

## What the workflow does
1. Starts an Ubuntu 22.04 container and installs the build tools at fixed versions (`scripts/setup-linux-builder.sh`).
2. Checks that the app's version, the core's tag or commit in `Cargo.toml`, the commit in `Cargo.lock`, the page and (on a tag) the tag agree
   (`scripts/check-release-pins.sh`).
3. Builds the PDF worker, the voice program, the app and the packages (`scripts/build-release.sh`, `--locked`). The script measures which glibc the programs
   need and writes it into the `.deb` and `.rpm`.
4. Looks into the packages: nothing may need more than glibc 2.35, the PDF worker and the voice program must be of the app's version, and the files in the `.rpm` must match its checksums
   (`scripts/check-linux-packages.sh`). Writes `SHA256SUMS` and keeps everything as the artifact `lectrice-linux-x64`.
5. In clean Ubuntu 22.04 and 24.04, Debian 12 and 13, Fedora 43 and 44: starts the AppImage with only a desktop's basic libraries, then
   installs the `.deb` or `.rpm` and starts that (`scripts/test-linux-packages.sh`). Each start gets an invented PDF and passes when the
   book is in the library, so the window, the page, the core, the PDF worker and PDFium all worked. Then the system's `ffmpeg` is installed and both start again: Lectrice must say in its log that it can make audiobooks.
6. In the same start it **listens**: with a real voice (`scripts/fetch-voice.sh`: the app's first model, checked against the app's own list) and a PulseAudio server whose loudspeaker is
   silent and recorded, the book stands open for 5 s, then Space is pressed. The log must say that the voice ran in its own program. The voice must come within 1 s, see "Silence after Play".

It runs on every version tag, and by hand under Actions → "Linux release files" → "Run workflow", which GitHub shows once the file is on `main`.

`scripts/smoke-test.sh <program>` and `scripts/check-linux-packages.sh <folder> <version>` also run on a laptop.

**Not covered:** how the voice sounds, a real loudspeaker, PipeWire, a real graphics card, Wayland, file dialogs, the download of a voice in the app (its files are checked daily, see "Voice downloads"), mounting the AppImage (it unpacks itself in a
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
| The voice for the listening test | SHA-256 in the app's list of models |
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

**What the AppImage takes from the system** beside the drivers: OpenGL ES (`libgles2`, on Fedora `libglvnd-gles`), which the web engine opens while it runs, and the CA certificates. Without the first no page appears, without the second
Lectrice ends with a message. Bare containers have neither. The usual installations of GNOME, KDE, Xfce, LXDE, LXQt, Cinnamon and MATE on Ubuntu 22.04 and Debian 12 have both (asked `apt` on 2026-12-25); systems put together by hand
may lack them. The web engine of the `.deb` and `.rpm` brings OpenGL ES along.

**System programs inside the AppImage.** Its start program sets `LD_LIBRARY_PATH` (and more) to the AppImage's libraries, for every program that Lectrice starts, too. Built on Ubuntu 22.04 these are older than what a newer system's
`ffmpeg` needs, so on Fedora no audiobook could be made. `scripts/appimage-system-program.sh` lies in the AppImage as `ffmpeg`, `xdg-open`, `gio` and `firewall-cmd`, takes those settings back and starts the system's program. **A new system
program that the app starts needs its name in `build-release.sh`.** When `ffmpeg` isn't installed, the log says that it doesn't run, not that it isn't there.

**Silence after Play.** The first files from this workflow were silent after Play for as long as a book had stood open. The clock of GStreamer's PulseAudio output ran while a clip was loaded and paused, and stood still
after Play until the sound had caught up. Measured without Lectrice: 1.20.3 (Ubuntu 22.04, so the AppImage everywhere) and 1.22.0 (Debian 12) do it, 1.24.2, 1.26.2 and Fedora 44's 1.28 don't. The page (core 0.5.1) now
loads a clip only when it is to be heard, which cures the AppImage and the `.deb` alike, so the AppImage needs no setting of its own. With the page before,
the test above failed on Ubuntu 22.04 and Debian 12, for the AppImage and the `.deb` (8.6 to 9.4 s); with the new one the voice came after 0.19 to 0.24 s. In the run that built the files of 0.3.0 it came after 0.08 to 0.10 s on all six systems, from all three kinds of file.

**The end of a short sentence.** GStreamer 1.20.3 has a second fault: on a busy computer it sometimes loses the end of a clip shorter than about a second, and the reading stood still there. The page (core 0.5.1) notices the end itself. It is too
rare for the test above: about once in 200 very short sentences with a load average of 30. To look for it again: a book of very short sentences in several windows beside programs that only count, and a count of the sentences in the log.

**The AppImage's web engine is older.** It carries Ubuntu 22.04's WebKitGTK, which Ubuntu last updated in January 2026; Ubuntu 24.04 has 2.52.6
from November. Security fixes since then are missing. The `.deb` and `.rpm` use the system's engine, so the README recommends them.

## Voice downloads
`.github/workflows/voice-downloads.yml` checks every voice in the app's list each day, and by hand under Actions: it must be there, with the exact size, and with the checksum that GitHub's API gives. On Sundays, or with "full",
it also downloads the files and computes the checksum. On a laptop: `scripts/check-voice-downloads.mjs [--full]`.

It exists because sherpa-onnx replaced the file of "Full quality" on 2026-10-26, and nobody noticed until December that no version could download it any more.

- **Red:** first look whether GitHub has a problem. If a file really changed or is gone, make a release with a new tag and a new address. Never publish another file under the same address; for releases made since 29 December 2026 GitHub refuses it.
- The list is the one on `main`. Older versions of the app have older lists.
- Whoever changed the schedule last gets GitHub's mail about a red run. **GitHub stops scheduled runs after 60 days without a commit** and sends a mail before; turn them on again under Actions.

## Release checklist
Only `main` and version tags are pushed.

**What can't be undone** (since 29 December 2026, in all three repos): a `v*` or `model-*` tag can't be moved or deleted, and a published release takes no new, other or fewer files. So a tag is pushed only when its commit is final, a
release is published only when its files are tested, and **a fault found later gets a new version number**, also when only a tag was pushed. A run that failed for a reason outside the code (a server that didn't answer) may be started again.

**Every release is made in this order:**
1. A **draft** for the tag (`gh release create vX.Y.Z --draft --verify-tag`, with `--prerelease` for a beta), with the notes and **every** file, `SHA256SUMS` too. A draft can still be changed and isn't public.
2. Download all files of the draft into a new folder (`gh release download vX.Y.Z`), `sha256sum --check SHA256SUMS`, compare with the sums of the files that were tested, and count them: is one missing?
3. Start and hear the downloaded files once more. Then publish (`gh release edit vX.Y.Z --draft=false`).

**1. Core (`lectrice`)**
- [ ] `CHANGELOG.md` has the date. All tests of the core and the page, and both apps built and tried on a laptop with exactly this commit.
- [ ] Push `main` **without the tag**. The apps point to this commit (`rev`) and are built and tested with it. A fault of the core is cured on `main`, and the apps point to the new commit: no version number is lost.
- [ ] When the files of both apps are tested: tag exactly the commit that the apps point to, push the tag, and release as above; it has no files of its own. This comes before the apps' tags, whose runs need it.

**2. Desktop (`lectrice-desktop`)**
- [ ] `Cargo.toml`: the six core crates point to the core's new commit, `rev = "<all 40 characters>"`. That stays so in the release: another pin would be another build, and its files would have to be tested again. `CHANGELOG.md` has the date.
- [ ] Without `.cargo/config.toml`, run `cargo update --workspace`. (With `-p` it fails when the lock file has our crates without a source.) `git diff Cargo.lock` must show six
      `source` lines and nothing else.
- [ ] `scripts/check-release-pins.sh` must pass, and the tests, and `scripts/check-voice-downloads.mjs`. The check takes a commit only when it is written in full and is on the core's `main` on GitHub,
      and, for a version tag of the app, only when the core's tag of that version stands on it.
- [ ] Push `main` **without the tag** and run both workflows by hand, for Linux and for Windows ([windows-release.md](windows-release.md)). They must be green on all six Linux and both Windows systems.
- [ ] `scripts/fetch-release-files.sh <run id> <new folder>` for each of the two runs (`gh run list` shows the ids). It takes only files of a green run of this repo that built the commit checked out here, on
      GitHub's `main`, with the checksum GitHub states, and prints run, commit and checksums. Test those files.
- [ ] A fault: cure it on `main`, and run both again. No tag has been made yet, so the version number stays.
- [ ] Tag exactly that commit and push the tag. The tag starts the workflows once more, as a check: wait until both are green. The files that were tested are published, not the ones of these runs. `sha256sum --check SHA256SUMS` in both
      folders right before.
- [ ] Release as above, a pre-release: the notes from `docs/releases/`, the three Linux files, the Windows installer, FFmpeg's source and build scripts, and one `SHA256SUMS` over all (its lines also go into the notes).

**3. Android (`lectrice-android`)**
- [ ] `rust/lectrice-ffi/Cargo.toml`: the five core crates point to the core's new commit (`rev`). `CHANGELOG.md` has the date.
- [ ] `cargo update --workspace` as above: five `source` lines. `node scripts/licenses.mjs` must change nothing.
- [ ] The tests of `core:model` read `shared-cases/` in `../lectrice`: that checkout must be at the core's commit.
- [ ] Push `main` without the tag, run its workflow, build the same APK here without a signature, and sign GitHub's with `scripts/sign-release.sh <run id> <new folder> <unsigned APK built here>`: the third one is
      required, nothing is signed that wasn't compared with it (its `docs/android-release.md`). Test the signed APK, push the tag, then release as above, a pre-release: the notes, the APK and `SHA256SUMS`.

**Who tests what**
- The workflows: starting, reading a PDF and reading it aloud on six Linux and two Windows Server systems, and on Windows also updating and uninstalling.
- By hand: AppImage and `.rpm` from the artifact, with sound, export, a voice download, and updating over the last version with a library; the Windows installer on a real PC; the APK on a phone.
- The `.deb` on a real Ubuntu or Debian, with sound and the file dialog. Nobody has done this yet.
