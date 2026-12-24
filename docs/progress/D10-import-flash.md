# D10 · The "jumbled" flash after importing a PDF (Opus, 2026-10-25)

After D9 the user still saw the screen jumbled for a split second after importing a PDF. D9 had only driven the app
with a file injected into the page, so the file dialog never opened, and it had no real frames under native Wayland.
This time the real click and the real dialog were used, under KWin on native Wayland, with every frame captured.

**Result: the app draws no broken frame.** The jumble is KWin's close animation for the **"Select File" dialog**
(the default *Scale* effect, about 0.2 s). The dialog shrinks and fades out on top of the Lectrice window. It covers
almost the whole window, and at that moment the page underneath changes screens, sometimes two or three times. For
about 12 frames you see two or three screens on top of each other. Nothing changed in shipped code. No new `.rpm`,
and the Windows installer and `release-for-windows/` were not touched.

## How it was tested

- **App:** the D9 `.rpm` files, unpacked with `rpm2cpio`. A temporary probe (`src-tauri/examples/d10_probe.rs`,
  `lectrice_desktop::builder()` + the rpm's `dist/`, release + `tauri/custom-protocol`, put next to the rpm binary so
  it finds the bundled pdfium) loaded a small driver script and could import a model after a delay. It was
  **deleted after the runs**. `dist/` was rebuilt from the main repo's current `frontend/`, and the asset hashes match
  the rpm's. Scratch `XDG_*` folders, a private session bus, the local int8 model.
- **Compositor:** a nested `kwin_wayland` (KWin 6.6.4, default settings and effects) on its own socket, running in a
  window on the real Plasma session. That puts it on the **same GPU as the user's desktop**. `--virtual` can't be
  used: it chooses the NVIDIA GPU, and there the app quits at once with a Wayland protocol error
  (`wp_linux_drm_syncobj_surface_v1: explicit sync is used, but no acquire point is set`). The real session never
  takes that path (see below).
- **Frames:** KWin's `org.kde.KWin.ScreenShot2.CaptureActiveScreen`, called in a loop at 45–50 frames/s, keeping
  each frame that changed. Wall-clock times line up with a `requestAnimationFrame` log in the page, which records the
  layout boxes of the top-level elements and the first reading-view blocks.
- **Input:** a small Wayland client using KWin's `org_kde_kwin_fake_input`. It does the real click on **Open PDF…**
  (or the first-run **Open a PDF…**), then in the GTK "Select File" dialog: Ctrl+L, types the path, Enter.
- **PDFs, all invented:** a book-like 147-page PDF (16 chapters × 6 sections, a contents page, running headers, page
  numbers, code listings, an outline: 1,180 blocks in the reader) and a short 5-page one. No real book was
  opened or played.

## What the frames show

| Run | Frames |
|---|---|
| Library, file put into the page's input (D9's way), 147 pages, 2 runs | library → "Reading copper-lantern.pdf…" → "Opening document…" → finished reader. Clean. The page log shows a first layout with the `content-visibility` placeholder heights (blocks 1–3 at 112 px), corrected one frame later. That layout is **never on screen**: the screen holds "Opening document…" until the finished reader appears. |
| Library, **real dialog**, 147 pages, 4 runs | ~10 frames (0.2 s) of the dialog shrinking and fading over the library, which by then already shows "Reading book.pdf…" (header, drop-zone text and dialog columns mixed). Then "Reading…", "Opening document…", the reader: all clean. |
| First run ("The voice is ready" → **Open a PDF…**), **real dialog**, short PDF | The dialog fades over "The voice is ready" (the window's last frame from before the dialog), then over "Reading short.pdf…". The reader appears 0.1 s after the fade ends. Three screens in 0.3 s: this looks most like "jumbled / out of order". |
| Same as the library run, `WEBKIT_DISABLE_DMABUF_RENDERER=1` | Same blended frames. Not a rendering-path problem. |
| Same as the library run, KWin's open/close effects turned off (`[Plugins] scaleEnabled=false, fadeEnabled=false, …` in the scratch `kwinrc`) | **No blended frame.** Dialog → library (one frame of the window's last pre-dialog frame) → "Reading…" → reader. |

So the effect setting decides it: with KWin's animation off, the mixed frames are gone. The WebKit renderer and
the app's own layout make no difference. The one frame of the old screen after the dialog closes is the window's last
frame from before the dialog. While the dialog covers the window, the compositor holds back the window's frame
updates, so that frame stays on screen until WebKit sends a new one. That's normal and lasts one frame.

## The NVIDIA idea (`WEBKIT_DISABLE_COMPOSITING_MODE` / `WEBKIT_DISABLE_DMABUF_RENDERER`)

This laptop is hybrid. The screen (`eDP`) is driven by the **AMD Radeon 680M**. Plasma's KWin renders on it
(`supportInformation`: radeonsi, Mesa 26.0.3). The second graphics card runs nothing (`nvidia-smi`: no processes). The app
started in the real session opens only the AMD render node (`/dev/dri/renderD128`) in its UI process and in
`WebKitWebProcess`, and no `/dev/nvidia*` device. glvnd loads NVIDIA's EGL library, but nothing renders through it.
So WebKitGTK + NVIDIA is not the cause here, and setting those variables at start would only cost speed: the
`DMABUF` run above shows the same frames. **No env var was added.**

## Fix

Nothing to fix in the app's code. The app's frames are complete and in order. The mix comes from the desktop's
window-close animation, which the app can't turn off for its dialogs. Over a remote desktop, the fade is also
video-encoded, which makes it look worse.

Things the user can choose (design/UX items, **not built**):
1. **Leave it.** On the PC itself it's the usual 0.2 s dialog close animation, as in any app.
2. On their own desktop: *System Settings → Animations → Window open/close animation* set to *Fade* or *None*
   (or a faster *Animation speed*). The "effects off" run shows that removes the mix.
3. App option, a timing/visual change for the brief → Fable flow: keep the screen under the dialog still until the
   dialog has gone (show "Reading …" about 250 ms after the window has focus again; the import itself would still start at
   once). The fade then plays over a still screen, like in other apps, at the cost of a short wait before "Reading…".
4. App option: open PDFs with the desktop's own file dialog through the Rust side (the portal, the same path as
   "Import from file…" for models). On KDE that's the Plasma dialog, which is usually smaller than GTK's. Its close
   animation still plays, so this only softens the effect.

## Checks

| Check | Result |
|---|---|
| Shipped code | unchanged (main repo `frontend/` untouched; desktop repo: only this report) |
| `dist/` rebuilt (`LECTRICE_MAIN_DIR=../lectrice scripts/build-frontend.sh`) | same file names/hashes as before and as in the rpm |
| `.rpm` / Windows installer | not rebuilt (no shipped change); `release-for-windows/`, `SHA256SUMS`, `W2.md` untouched |
| Frontend tsc/oxlint/test/build, desktop fmt/clippy/test | not rerun: no code changed since D9's green run |

Cleanup: the probe example and its binary, the unpacked rpm, scratch app data, model copies and all captures are
gone. Nothing from the user's books was opened, played or logged. Logs held only ids, counts and timings.
