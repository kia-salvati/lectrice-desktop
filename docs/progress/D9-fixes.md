# D9 · Two bugs from the user's Linux test (Opus, 2026-10-25)

1. A constant "zzzz" buzz under the voice (heard over a remote desktop).
2. The "import successful" screen jumbled for a split second after importing a PDF.

Nothing committed or pushed. Main repo `frontend/` on `feature/desktop-support`: 3 small edits. Desktop repo: docs
only (plus the rebuilt installers).

## Bug 1: the buzz is not in the app's output

The user then heard the voice on the PC itself with no buzz, so this part is a short digital check, as asked.

How: the real app (the rpm's files unpacked with `rpm2cpio`, scratch `XDG_*`, the local fp32 model, private session
bus) played an **invented** 3-chapter PDF into a PulseAudio null sink (`PULSE_SINK`), recorded from the sink's monitor
with `parecord` (float32, 48 kHz, stereo). It played about 12 s at 1× and 12 s at 1.5×. Then the app's own core
returned the WAVs of the sentences it had played (`GET lectrice://localhost/api/documents/{id}/sentences/{n}/audio`,
from the audio cache, so the same bytes). Analysis with numpy (`~/.local/opt/ort-venv`).

| Check | Result |
|---|---|
| Core WAV | PCM s16le, 24 kHz, mono, `audio/wav` |
| Output stream | 48 kHz float stereo, L = R, peak 0.44 (no clipping; 0 samples ≥ 0.999) |
| Silence between sentences (1× and 1.5×) | **exact digital zeros**: 4,327 of 4,424 quiet 10 ms frames are 0.0, the rest are fade edges ≤ −60 dBFS. A constant buzz would fill these gaps |
| Played vs core, sentences 0–2 at 1× (core upsampled ×2, aligned by cross-correlation) | gain 0.99–1.00; residual 45–55 dB under the voice in every band up to 9 kHz; above that only the resampler's low-pass (less energy at 9–12 kHz, nothing above 12 kHz: −100 dB) |
| Clicks or jumps | none (the largest second difference is 1.7× the 99.99th percentile, normal for speech) |

So the app sends the voice out clean, with no added noise, hum or crackle, at 1× and 1.5×. The buzz is added later,
in the remote desktop's audio path (its capture, resampling or codec). The browser comparison was skipped because the user's
own test settled it. No playback code changed.

## Bug 2: what flashed, and the fix

Reproduced with the real app and the real UI, in three ways (a temporary probe built from `lectrice_desktop::builder()`,
deleted after):
- WebKit's own snapshots of the web view, every ~30 ms, around the import;
- the window's real frames at 60 fps (`GDK_BACKEND=x11`, `ffmpeg -f x11grab -window_id`);
- a `requestAnimationFrame` log in the page of the layout boxes of every top-level element, written only when they change.

Plain library import (the drop zone's **Open PDF…**), small and 320-page invented PDFs: every frame was clean
(library → "Reading …" → "Opening document…" → reader). No stray CSS or layout state. The desktop CSS chunk is
loaded before `DesktopApp` mounts (Vite waits for it), so it never applies late.

The first-run path showed two wrong frames. That's the import-successful screen: import a model → **The voice is
ready** → **Open a PDF…**:

| Frame | What showed | Why |
|---|---|---|
| "The voice is ready", first frame | the sample card without its "Heart · American English" line; one frame later the line appears and the card grows | the voice name comes from `/api/voices`, asked only once the engine is ready; the empty `<span>` had no height |
| right after the PDF was picked | the **idle library** ("Open a PDF to start listening" and its long text) for one frame, then "Reading invented.pdf…" | the library got the handed-over file in a `useEffect` (after paint), and `importFile` set "importing" only after an `await` (the PDF-header check) |

Fixes (main repo `frontend/`):
- `src/pages/LibraryPage/LibraryPage.tsx`: the hand-over of `fileToImport` runs in `useLayoutEffect`, before the first paint.
- `src/hooks/useLibrary.ts`: `importFile` sets `importing` before its first `await`, so that update is part of the same
  paint. (Web: a file that isn't a PDF now shows "Reading …" for a moment before the error; nothing else changes.)
- `src/desktop/components/SampleCard/SampleCard.tsx`: the voice line holds its height (a no-break space) until the
  name arrives. Same look once loaded.

After the fix (same capture): "The voice is ready" keeps its size from the first frame, and the next frame after the
pick is "Reading invented.pdf…". The page log shows no idle drop zone.

Not reproduced: a garbled ("jumbled") image. At 60 fps every frame here was a complete, correct screen. If the user still
sees a garbled flash, the likely cause is the same as the buzz: the remote desktop's video encoder blurs or breaks up big
full-window changes (light/dark screen swaps) for a moment. Worth a look at the screen itself. Not covered: real frames
under native Wayland (no capture tool without a portal prompt). WebKit's snapshots there showed the same clean
sequence.

Left as is (same in the web app): under "Reading …" the line "Loading recent documents…" becomes "No documents yet…"
while the PDF is read. Not a jump, just text. If wanted, that's a small design item for Fable: hide the recent list
while importing.

## Checks

| Check | Result |
|---|---|
| Frontend `npx tsc -b`, `npm run lint`, `npm test` | ok, 37 passed |
| Web `npm run build` + `grep -rlE "tauri\|__TAURI\|convertFileSrc\|lectrice:\|Voice setup\|Export audiobook\|kokoro-en-v1_0\|model-status\|export_save_as\|The voice is ready" dist/` | nothing found |
| Desktop `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` | ok; shell 38, infra 69 (+2 ignored) |
| `.rpm` (`scripts/build-release.sh --bundles rpm`) | `Lectrice-0.1.0-1.x86_64.rpm` 24,401,366 B, sha256 `831b7121fe8f6eab5e05c540fd573c1f4fc9cbb6bade9ff21d6f5e4f50d4ac96`; no path of the home folder in the binary |
| Windows (`LECTRICE_MAIN_DIR=../lectrice scripts/build-windows.sh`) | `Lectrice_0.1.0_x64-setup.exe` 13,746,152 B, sha256 `04c73a0bf9f0fb9e22e62ffce3865f2196bd25527d78ccce4bfd6bf72117c9fb`; copied to `release-for-windows/`, `SHA256SUMS` rewritten and checked, `W2.md` updated |

Logs: the probe runs logged only ids, counts and ms (sentence-audio paths carry the document hash and sentence
number). No real book was opened or played.

Cleanup: the probe example, its two temporary dev-dependencies (`Cargo.toml`/`Cargo.lock` restored byte for byte),
the captures, the scratch library and model copies, the null sink and the scratch servers are gone. Left behind:
empty `target/d9/xdg*/data/kwalletd/` folders, recreated by `xdg-desktop-portal-kde` processes the private session
buses started (same as D8; they go away at logout).

## For the user

```
sudo dnf reinstall ./target/release/bundle/rpm/Lectrice-0.1.0-1.x86_64.rpm
```
(from `lectrice-desktop/`; the version is still 0.1.0, so `reinstall` and not `install`). Windows: copy
`target/x86_64-pc-windows-msvc/release-for-windows/` over again; `Get-FileHash` gives `04c73a0b…17c9fb`.
