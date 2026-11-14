# D12 · Our models in the manifest, and the AppImage build (Opus, 2026-10-25)

Branch `feature/v0.2-models` in this repo **and** in the main repo (the page lives in `lectrice/frontend/`).
Everything is uncommitted, for review.

## 1. Model release "Fast" (main repo)

- Tag `model-kokoro-lectrice-fast-v1` on `main` (`1a7ce1e`, lightweight, like the Small tag), pushed alone.
- GitHub pre-release https://github.com/kia-salvati/lectrice/releases/tag/model-kokoro-lectrice-fast-v1 with
  `kokoro-lectrice-q8-multi-lang-v1_0.tar.bz2` (140 395 500 B,
  sha256 `f9ecc2e7135a86251ddb79fcea79503e9bab6b601cba1eb76ffee01e6e07adb3`), `NOTICE.txt`, `SHA256SUMS`.
- Archive made like Small's: `tar -cjf` of `models/kokoro-lectrice-q8-multi-lang-v1_0/` (its own `SHA256SUMS`
  checked first, 420 entries, one root folder). Notes follow Small's layout (three-model table, what changed, use,
  license). Staged notes: `target/model-release-fast/` (the local archive copy was deleted).
- Verified: downloaded back from GitHub, sha256 matches; GitHub's asset digest matches too.

## 2. Model manifest (desktop)

| id | name | variant | engine id | download | on disk |
|---|---|---|---|---|---|
| `kokoro-en-v1_0-fast` | Fast | `fast` | `kokoro-v1.0-lectrice-fast-v1` | 140 MB | 169 MB |
| `kokoro-en-v1_0-fp32` | Full quality | `fp32` | `kokoro-v1.0` (unchanged) | 350 MB | 384 MB |
| `kokoro-en-v1_0-small` | Small | `small` | `kokoro-v1.0-lectrice-small-v1` | 140 MB | 169 MB |
| `kokoro-en-v1_0-int8` | Smaller (old), **retired** | `int8` | `kokoro-v1.0-int8` (unchanged) | 132 MB | 173 MB |

What changed:

| File | Change |
|---|---|
| `crates/lectrice-desktop-infra/src/models/manifest.json` | Fast first (the default), Full quality, Small; the official int8 kept as `retired: true`. New fields `engineId`, `extraFiles` (`NOTICE` for our bundles), `retired`. `installedBytes`/`filesSha256` computed from the bundle folders with the app's digest rule (the script reproduced fp32's pinned values first) |
| `models/manifest.rs` | `ModelVariant` gains `Fast`, `Small`; `Bundle` gains `engine_id`, `extra_files`, `retired`; extra files are kept and required; tests for order, retired, unique ids, allowed URLs, NOTICE |
| `models/import.rs` | a folder import tries only bundles whose required files are all there (three bundles share `model.int8.onnx`) |
| `models/installer.rs` | `InstallState::is_about(bundle_id)` |
| `speech.rs` (new) | `BundleSpeechEngine`: wraps the core's Kokoro engine and reports the bundle's engine id (the core names engines by model-file slot only) |
| `src-tauri/src/composition/mod.rs` | `EngineChoice` carries `engine_id`; `engine_choice(dir, &Bundle)`; every non-fp32 bundle loads the core's int8 slot; the loaded engine is wrapped |
| `src-tauri/src/voice_models.rs` | exports matched by `bundle.engine_id`; a retired bundle is listed only while installed, partly downloaded or named by the current job |
| tests | updated; new: retired listing + a folder that shares SMALL's model file name installs as the retired bundle; official ids equal the core's ids; real fp32 → Fast engine swap reports the Fast id |
| `licenses/common/kokoro.txt` | says where Fast and Small come from and that their NOTICE is kept |
| `docs/2026-10-24-desktop-model-contract.md` | ids, variants, names, sizes, order, engine ids, retired rule, NOTICE, import order |

**Existing installs:** nothing on disk is moved or deleted. fp32 and int8 keep their bundle ids and engine ids, so
the saved active bundle, cached clips, voice samples and unfinished exports of desktop 0.1.0 stay valid. An installed
int8 shows as "Smaller (old)" with a note pointing to Fast, still usable and deletable; a paused int8 download can be
resumed or cancelled. Once deleted, it disappears from the list.

**Page (main repo `frontend/`, branch `feature/v0.2-models`):** `ModelBundleId`/`ModelVariant` gain fast/small;
per-variant notes for all four; `RECOMMENDED_VARIANT = 'fast'` ("Not sure? Pick Fast."); "All have the same 28
voices"; the no-space offer is now "Download Fast instead" (only when Fast needs less than the bundle that didn't
fit); wrong-file messages name the three offered archives; mock shell and tests updated. No new UI, only data and
copy in the existing cards.

## 3. AppImage build

Cause: `failed to run linuxdeploy` comes from Tauri's GStreamer plugin script, which stops with
"patchelf not found" (`patchelf` isn't installed; installing needs sudo). The `~/.cache/tauri/` tools are fine: the
cached linuxdeploy differs from GitHub's digest only because Tauri blanks its AppImage magic (bytes 8–10); with them
restored it matches `36a2d7e2…5c62`.

Fix in `scripts/build-release.sh`:
- the three Tauri AppImage tools are checked against pinned SHA-256s (linuxdeploy with its magic restored in a temp
  copy); a missing one is downloaded from Tauri's exact URL and checked before use; a mismatch stops the build;
- without a system `patchelf`, the one inside the checked linuxdeploy AppImage is extracted to a temp folder and put on
  `PATH` (nothing installed);
- one temp folder for the GStreamer plugin links and the tools, removed on exit.
`linuxdeploy-plugin-appimage` is a "continuous" upload: when it changes upstream, a fresh download fails the check
and the pin has to be updated after checking the new digest.

## 4. Checks

| Check | Result |
|---|---|
| `cargo fmt`, `cargo clippy --workspace --all-targets -D warnings` | clean |
| `cargo test -p lectrice-desktop-infra` | 72 passed, 2 ignored |
| ignored `the_real_model_folders_import_against_the_builtin_manifest` | passed for all four real folders (pins correct) |
| `cargo test --release --workspace` (same rustflags as the release script) | src-tauri 41 passed, infra 72 passed |
| real engine swap fp32 → Fast (`a_reload_swaps_in_the_other_model`) | ran (not skipped), Fast speaks the sample under its own id |
| frontend `tsc -b`, `oxlint`, `npm test` | ok, ok, 46 passed |
| web `npm run build` + D9's desktop-string grep (plus `kokoro-lectrice`) | nothing found |
| release-script dry run (fake `cargo`) | tools verified, `patchelf 0.19.1` found from linuxdeploy |
| `scripts/build-release.sh` (rpm, deb, AppImage) | see §5 |

Not run: the ignored real download of Fast through the app's installer (140 MB, slow metered link here; the asset
was verified by a separate download instead).

## 5. Release build

`LECTRICE_MAIN_DIR=../lectrice scripts/build-release.sh` (all three targets) finished: **the AppImage builds again**.
Files in `target/release/bundle/` (still version 0.1.0; bump when releasing):

| File | Bytes | SHA-256 |
|---|---|---|
| `rpm/Lectrice-0.1.0-1.x86_64.rpm` | 24 399 483 | `3d60aa40…c53bb` |
| `deb/Lectrice_0.1.0_amd64.deb` | 24 389 374 | `937b81a4…4d288` |
| `appimage/Lectrice_0.1.0_amd64.AppImage` | 134 822 392 | `74f3f4a9…0a60f` |

The bundled page has the new model names and archives (`dist/`). Not tried by hand: installing the packages and
downloading Fast through the first-run screen (a manual check for the user: first run shows Fast, Full quality,
Small; Fast downloads 140 MB and reads).

## 6. Disk problem found (needs the user)

The build failures on the way (`ld … Bus error`, "No space left on device", KDE's "Disk full?") were not data space:
`/home` is btrfs and its **metadata is full** (`Metadata, DUP: total=2.00GiB, used=1.78–1.80GiB`) while almost all
of the device is allocated to data chunks (`Data total 91.6 GiB, used ~76 GiB`), so metadata can't grow. Any build
can fail at random until it is fixed. Fix (needs sudo, safe, takes minutes):
`sudo btrfs balance start -dusage=50 /home` (returns half-empty data chunks to free space so metadata can grow).
Deleting many small files also helps (the Bazel cache has ~463k files: `bazel clean --expunge`). I deleted only
`lectrice-desktop/target/debug` (rebuildable) and ran the Tauri tests in the release profile instead.

## 7. Open questions

1. Retired official int8: listed as "Smaller (old)" only for people who have it. OK, or should the app offer to
   delete it / switch to Fast once?
2. Note texts per model (`frontend/src/desktop/config.ts` `VARIANT_NOTE`) are mine; adjust if wanted.
3. Fast is preselected only by the hint text, not as a pre-checked radio (kept the approved UX1 behaviour).
4. The Android manifest should use the same bundle and engine ids (not touched here).
5. The core's `KokoroVariant` still knows only fp32/int8 slots; the desktop wraps the engine for its id. Moving
   per-bundle engine ids into the core (e.g. an `engine_id` in `KokoroSettings`) would let Android reuse it; a core
   change for a later release.
