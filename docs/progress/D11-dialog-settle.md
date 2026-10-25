# D11 · Let the file dialog close before the screen changes (Fable, 2026-10-25)

Built from `docs/2026-10-25-desktop-dialog-settle-brief.md`. Code in the main repo `lectrice/frontend/` on
`feature/desktop-support`, uncommitted. The desktop repo got only this report; no Rust code and no `backend/` change.

## What changed (main repo `frontend/`)

| File | Change |
|---|---|
| `src/config/constants.ts` | `FILE_DIALOG_SETTLE_MS = 250`, `FILE_DIALOG_SETTLE_MAX_MS = 1000` |
| `src/utils/fileDialogSettle.ts` (new) | `DialogSettleEnv`, `browserDialogSettleEnv` (reads `document`/`window` lazily inside the methods), `waitForFileDialogToClose(env, { settleMs, maxMs })`, `createDialogSettleGate(wait)` |
| `src/hooks/useAfterFileDialog.ts` (new) | returns `run(deliver)`; one gate per component, built in the effect body (StrictMode-safe), disposed on unmount |
| `src/components/DropZone/DropZone.tsx` | input `onChange`: `if (file) afterFileDialog(() => onFileChosen(file));`; the `value = ''` reset still runs at once |
| `src/desktop/DesktopApp.tsx` | first-run input `onChange`: `afterFileDialog(() => { setFileToImport(file); goToLibrary(); })`; comment above the input mentions the wait |
| `tests/utils.test.ts` | the 9 cases from the brief (`t.mock.timers`, a fake env, resolve counting) |

Settle algorithm as specified: reduced motion → resolve at once; otherwise a 250 ms settle timer, (re)started by
`hasFocus()` at the call and by every `window` `focus`, and a 1000 ms cap; the first to fire resolves, clears both
timers and removes the listener. The gate ignores a second `run` while one is pending and drops the action after
`dispose()`. Drag and drop (`LibraryPage.handleDrop`), `useLibrary`, the `useLayoutEffect` hand-off and D9's fixes
are untouched.

## Checks

| Check | Result |
|---|---|
| `npx tsc -b` | ok |
| `npx oxlint` | ok, no findings |
| `npm test` | 46 passed (37 before + 9 new) |
| `npm run build` + the D9 grep for desktop-only strings in `dist/` | built; grep finds nothing |
| `npx vite build --mode desktop` | built |
| Desktop repo `scripts/build-frontend.sh`, `cargo fmt/clippy/test` | not run: no Rust change, and the orchestrator asked to leave the desktop repo's code alone |

### Headless Chrome (Google Chrome 154, `--headless=new`, network blocked with `--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1"`)

The mock-mode build (`vite build --mode mock`) served from the scratchpad; a CDP script put an invented 60-byte
`invented.pdf` (`%PDF-1.4 …`) into the hidden input and fired `change` (what a dialog does), or dispatched a `drop`
on the drop zone. A `MutationObserver` records when an `<h2>` starting with "Reading " first exists, in ms after the
event. No book from `~/Desktop` was used; the log held only ms and booleans.

| Run | `hasFocus()` at `change` | "Reading …" first seen |
|---|---|---|
| A: focused at `change` (CDP focus emulation, Chromium's real path) | true | **252.7 ms**; not yet at 153 ms |
| B: unfocused, synthetic `window` `focus` at 402 ms | false | **653.7 ms**; not yet at 554 ms |
| C: never focused | false | **1002 ms** (the cap); not yet at 902 ms |
| D: drag and drop | – | **1.2 ms** (no wait) |
| E: `prefers-reduced-motion: reduce` (CDP media emulation) | false | **1.2 ms** (no wait) |
| F: `change` without a file (cancelled dialog) | – | never (nothing happened for 1.2 s) |

In every pick run `readingNow` was false right after `change`: nothing on screen changed at the pick. Headless
Chrome can't show the real WebKitGTK/KWin fade; the brief's step 3 (real frames under nested `kwin_wayland`), step 5
(KDE reduced motion) and step 6 (Windows) are still open for the orchestrator or the user.

## Literal readings

- "Keep resetting `event.target.value = ''` at once": in `DropZone` the reset line was already after the hand-off
  and stays there; both run synchronously inside `onChange`, so the order has no visible effect.
- "StrictMode note": the gate is created inside `useEffect` and stored in a ref; the cleanup disposes exactly the
  gate that effect run created, so after StrictMode's remount a fresh, live gate is in place.
- "`browserDialogSettleEnv` … read lazily": the three methods touch `document`/`window` only when called; the module
  imports fine in node (the tests import it).
- `createDialogSettleGate`'s `pending` resets after `wait()` resolves even when disposed; `disposed` is final, so
  nothing is delivered after `dispose()` either way.
- Tests check "not resolved at N−1 / resolved at N" by counting `.then` calls and flushing one microtask after each
  `tick`, as the brief describes; test 7 also asserts the fake env's remover ran once and a later `focus` leaves the
  count at 1.
- The brief's test 3 says "focused at 0, focus again at 200 → resolves at 450, not at 250": the test asserts not
  resolved at 250 and at 449, resolved at 450.

Cleanup: the headless check's server, Chrome profile, mock build and scripts live only in the session scratchpad;
the Chrome and server processes were stopped. `frontend/dist/` was rebuilt last in web mode.
