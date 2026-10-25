# Build brief: let the file dialog close before the screen changes (Opus, 2026-10-25)

For Fable. The code goes in the main repo `lectrice/frontend/` on `feature/desktop-support`. Don't commit.

## Why

D10 (`docs/progress/D10-import-flash.md`) showed the app draws no broken frame. The OS's close animation for the
file dialog (KWin *Scale*, about 0.2 s; Windows has one too) fades over the window **while the page switches
screens**: library → "Reading …", or first run "The voice is ready" → "Reading …" → reader. For about 12 frames you
see two or three screens on top of each other. The user's pick: **keep the screen still until the dialog has gone,
then show "Reading …" and carry on.** The fade then plays over a still screen, like in other apps. The cost is up
to about 250 ms more before "Reading …".

## Exact behaviour

When a PDF is picked **through a file dialog**:

1. The `<input type="file">` `change` event fires with a file.
2. **Nothing on screen changes**: no state update, no spinner, no route change, no button state. The screen under the
   dialog stays exactly as it was.
3. Wait for the dialog to settle (the algorithm below). Then do what happens today, in the same order: the library
   import (`onFileChosen(file)`), or on the first-run screen `setFileToImport(file); goToLibrary()`. "Reading …"
   then shows in the first frame, as after D9.

If the dialog is cancelled there is no `change` with a file, so nothing happens (same as today).

### Settle algorithm (`waitForFileDialogToClose`)

- If the user asked for reduced motion (`(prefers-reduced-motion: reduce)`), resolve at once. WebKitGTK maps GTK's
  "animations off" and WebView2 maps Windows' "Animation effects off" to this query, so there's no fade to wait for.
- Otherwise:
  - If `document.hasFocus()` is already true, start a **settle timer** of `FILE_DIALOG_SETTLE_MS` (250 ms).
  - Listen for `window` `focus`. Each `focus` (re)starts the settle timer.
  - A **cap timer** of `FILE_DIALOG_SETTLE_MAX_MS` (1000 ms), started at once, resolves no matter what, so the wait
    can never hang.
  - Resolve when the settle timer or the cap timer fires, whichever comes first. Then clear both timers and remove
    the `focus` listener.

Why this signal: `visibilitychange` doesn't fire for a dialog (the page stays visible), so it's useless here.
Chromium/WebView2 gives focus back to the window just before `change`, so `hasFocus()` is true and the wait is 250 ms
from `change`. WebKitGTK may send `change` before the window's `focus`, or keep `hasFocus()` true all along; both
paths end 250 ms after the later of the two. If no focus signal ever arrives, the cap ends it at 1 s.

### While waiting

- Ignore another pick (in practice impossible in 250 ms, but cheap to guard): one pending wait at a time.
- If the component unmounts during the wait, drop the pending action (don't import, don't navigate).

## Which paths

| Path | Applies | Why |
|---|---|---|
| Library **Open PDF…** (`DropZone`'s hidden input), web and desktop | **yes** | The dialog closes over a screen switch (idle → "Reading …") |
| First-run **Open a PDF…** (`DesktopApp`'s hidden input) | **yes** | The worst case: "The voice is ready" → "Reading …" → reader |
| Library "Choose another PDF" after an error | already covered | It goes back to the idle drop zone and its **Open PDF…** button, which is the row above |
| **Drag and drop** | **no** | No dialog |
| Import… ▾ model file/folder (first run and Settings → Voice model) | **no** | The dialog is the Rust side's native one, and the screen doesn't switch: the column changes in place from the shell's status events, which the page doesn't time. Leave it; revisit only if the user sees a blend there |
| Export "Save as…" | **no** | Not a PDF pick; the dialog closes onto the same screen |

**Web too, one code path.** A browser's file dialog has the same close animation, and the library's `DropZone` is
shared, so the wait lives in shared code and runs on both builds. No platform check.

## Files to change (main repo `frontend/`)

1. `src/config/constants.ts`: add
   ```ts
   /** How long the OS's file-dialog close animation gets before the screen under it changes (KWin's Scale effect ≈ 0.2 s). */
   export const FILE_DIALOG_SETTLE_MS = 250;
   /** The wait ends by then even if the window never reports focus again. */
   export const FILE_DIALOG_SETTLE_MAX_MS = 1000;
   ```
2. New `src/utils/fileDialogSettle.ts` (pure, no React, no import of `config/constants.ts`: the tests run in node,
   so the timings come in as arguments, like `checkPdfFile(file, maxBytes)`):
   - `interface DialogSettleEnv { hasFocus(): boolean; onFocus(listener: () => void): () => void; reducedMotion(): boolean }`
   - `browserDialogSettleEnv: DialogSettleEnv` (`document.hasFocus()`, `window.addEventListener('focus', …)` returning
     its remover, `window.matchMedia('(prefers-reduced-motion: reduce)').matches`). Read lazily inside the methods so
     importing the module in node doesn't touch `window`.
   - `waitForFileDialogToClose(env: DialogSettleEnv, timing: { settleMs: number; maxMs: number }): Promise<void>`: the
     algorithm above, using the global `setTimeout`/`clearTimeout`.
   - `createDialogSettleGate(wait: () => Promise<void>): { run(deliver: () => void): void; dispose(): void }`:
     `run` ignores calls while one is pending; it calls `deliver` only after `wait()` resolves and only if `dispose`
     wasn't called.
3. New `src/hooks/useAfterFileDialog.ts`: returns `run(deliver)`. One gate per component (`useState` initialiser or a
   ref), built with `() => waitForFileDialogToClose(browserDialogSettleEnv, { settleMs: FILE_DIALOG_SETTLE_MS, maxMs: FILE_DIALOG_SETTLE_MAX_MS })`;
   `useEffect` cleanup calls `dispose()`. StrictMode note: the cleanup runs once on the dev double mount, so build the
   gate in the effect body (or re-arm it there) so it still works after the second mount.
4. `src/components/DropZone/DropZone.tsx`: in the input's `onChange`, keep resetting `event.target.value = ''`
   at once, and wrap the hand-off: `if (file) afterFileDialog(() => onFileChosen(file));`. Drop (`LibraryPage`'s
   `handleDrop`) is unchanged.
5. `src/desktop/DesktopApp.tsx`: in the first-run input's `onChange`, after the `value` reset and the `!file`
   check: `afterFileDialog(() => { setFileToImport(file); goToLibrary(); });`. `DesktopApp` stays mounted, so the
   pending action is never dropped there. Update the comment above the input to mention the wait in a few words.

Nothing else changes: `useLibrary`, `LibraryPage`'s `useLayoutEffect` hand-off and D9's fixes stay as they are.

## Tests (`tests/utils.test.ts`, node `--test`, `mock.timers` from `node:test`)

Use a fake env: `hasFocus` from a variable, `onFocus` storing the listener (and counting removals), `reducedMotion`
from a variable. Enable `mock.timers` for `setTimeout`; check "resolved yet?" with a flag set in `.then`, flushing
microtasks (`await Promise.resolve()`) after each `tick`.

1. **Focused at `change`:** not resolved at 249 ms, resolved at 250 ms.
2. **Focus comes back later:** unfocused; not resolved at 600 ms; fire focus at 600; not resolved at 849; resolved at 850.
3. **A second focus restarts the settle:** focused at 0, focus again at 200 → resolves at 450, not at 250.
4. **No focus ever:** resolves at 1000 ms (the cap), not at 999.
5. **Cap wins over a late focus:** focus at 900 → resolves at 1000, not 1150.
6. **Reduced motion:** resolves without any tick and never registers a focus listener.
7. **Cleanup:** after resolving, the focus listener was removed and a later focus does nothing (no throw, no second
   resolve).
8. **"Reading …" never before the settle (the gate):** `createDialogSettleGate` with a `wait` that resolves only when
   the test says so. `run(deliver)`: `deliver` (which is what starts the import and shows "Reading …") is not called
   before the wait resolves, and is called exactly once after. Also: a second `run` while pending is ignored; after
   `dispose()` a pending `deliver` is never called.
9. **End to end through the real wait:** gate + `waitForFileDialogToClose` with the fake env (focused) and mock
   timers: `deliver` not called at 249 ms, called at 250 ms.

## Verification

1. `npx tsc -b`, `npm run lint`, `npm test` (all green, 9 new cases) and `npm run build` in `frontend/`; the web
   `dist/` grep from D9 still finds nothing desktop-only.
2. Desktop repo: `LECTRICE_MAIN_DIR=../lectrice scripts/build-frontend.sh`, then the usual `cargo fmt --check`,
   `clippy -D warnings`, `cargo test --workspace`.
3. Real frames, as in D10 (nested `kwin_wayland` with default effects, real click, real GTK dialog, invented PDFs
   only), library **Open PDF…** and first-run **Open a PDF…**: during the dialog's fade the window under it shows only
   the screen from before the dialog; the first frame with "Reading …" comes after the fade has ended; no frame
   blends two app screens. Log in the page (temporarily, ids and ms only) the time of `change`, of `focus`, and of
   the first "Reading …" frame, and note which branch WebKitGTK took (`hasFocus()` at `change`, focus after, or cap).
   Remove the log after.
4. Drag and drop still shows "Reading …" at once. Cancelling the dialog changes nothing.
5. Reduced motion (KDE *Animation speed* "Instant", or `gtk-enable-animations=false`): "Reading …" shows at once.
6. Windows (user's PC, via the checklist): Open PDF… and the first-run Open a PDF… show no blend; the short wait
   isn't noticeable.
7. Rebuild the `.rpm` and the Windows installer only if the orchestrator asks (as in D9).

Self-review the diff: no unused exports, no leftover log, comments only for the non-obvious (why we wait).
