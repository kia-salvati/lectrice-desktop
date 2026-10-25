# D5h · State wiring for the S1-A / S2-B / S3-A pieces (Opus, 2026-10-25)

The four "What Opus must wire" items of `D5g.md`, in the main repo's `frontend/` (branch `feature/desktop-support`,
**not committed**). No visual changes: Fable's components are unchanged except that nothing new was needed from them.
Nothing in this repo was touched except this note (W2 was building Windows here, so no real-app run; see Checks).

## What changed (main repo `frontend/`)

| Item | Files | How |
|---|---|---|
| 1 · `importKind` | `desktop/hooks/useModelSetup.ts`, `desktop/commands/{types,tauri,mock}.ts`, `desktop/DesktopApp.tsx` | `useModelSetup` keeps `importKind` (default `archive`), set when `importModel(kind)` is called (the import's status can arrive before the command answers). `modelImport` now resolves to `false` when the native dialog was cancelled (the shell already returns `null` then), and the hook puts the previous kind back, so cancelling a folder pick never turns an earlier file failure's copy into folder copy. `DesktopApp` passes `setup.importKind` to `FirstRunPage` and `VoiceModelTab` (placeholders gone). |
| 2 · `railOpen` | `pages/ReaderPage/readerShell.ts`, `pages/ReaderPage/ReaderScreen.tsx`, `desktop/DesktopApp.tsx` | `ReaderShell.onRailShownChange(shown)`: `ReaderScreen` reports `chapters.railShown` on every change and `false` when it unmounts (library, setup screen, another book). `DesktopApp` keeps it as `railShown` → `DesktopExportToast railOpen`. |
| 3 · `revealFailed` | `desktop/utils/exportPhase.ts`, `desktop/utils/exportSaves.ts` (new, pure), `desktop/hooks/useExportSaves.ts`, `desktop/DesktopExportToast.tsx` | New save state `{ kind: 'revealFailed' }`: "Show in folder" that fails with anything but `ExportNotFound` → the toast's "Couldn't open the folder". It keeps the path a Save as in this session moved the file to (so the toast/panel still know it's saved), and a later reveal that works clears it (back to ready/saved). The entry rules moved to `utils/exportSaves.ts` so they are tested without React. **Panel:** no new phase: `revealFailed` maps to the job's own phase (`done`/`saved`), as the mockup (only the toast shows it) and the brief's "panel shows its existing error" (the panel has none for this). |
| 4 · "Open book" | `readerShell.ts` (`openAtExport`, `onOpenedAtExport`), `ReaderScreen.tsx`, `DesktopApp.tsx` | `DesktopApp` remembers the book (`openAtExportFor`); the reader for that book opens its popover in the same render and, once it's on screen, scrolls the export section into view (`scrollIntoView({ block: 'nearest' })` on a wrapper `<div>` around the shell's panel only; the web's panel has no wrapper) and clears the request. Works when the toast sits over that book's reader too (no remount). The request is also cleared by the reader's Back, so a later open from the library starts closed. |

Literal readings / my defaults:
- "Open book" opens the popover on the export section from **both** toasts that have it (`fileGone` and the older
  "Export stopped"): the stopped export's "Continue" lives in the same section. Say if "stopped" should only open the reader.
- The popover isn't focused or moved to the export section's first button; only scrolled (keyboard users land on the
  pill as before).
- `modelImport`'s signature change (`Promise<boolean>`) is frontend-only; the shell's command already answers `null` on cancel.

## Checks

| Check | Result |
|---|---|
| `npx tsc -b`, `npx oxlint` | ok, no warnings |
| `npm test` | 37 passed (was 36): new test for the reveal-failed entry rules; the phase test covers `revealFailed` → `done`/`saved`; the mock's import answers `true` |
| `npm run build` (web) | ok; `grep -rlE "tauri\|__TAURI\|convertFileSrc\|lectrice:\|Voice setup\|Export audiobook\|kokoro-en-v1_0\|model-status\|export_save_as\|Unpacked model folder\|Couldn't open the folder\|file manager didn" dist/` finds nothing |
| `vite build --mode desktop` (scratch outDir, deleted) | ok (`ui-*.js` 53 kB) |
| Headless Chrome, the real `DesktopApp` over the mock shell + mock API (scratch harness, network blocked, an export of the invented "Long Book" ends 2 s in) | see below; no console errors |

Browser run (1280×800 and 1280×520):
- Reader with the rail open: toast centred (x 464–816), 80 px (5rem) above the bottom, `railOpen` class; close the rail →
  bottom-left at once; reopen with the handle → centred again; library → bottom-left.
- "Show in folder" with `revealError: 'Internal'` → "Couldn't open the folder · The Long Book · your file manager didn't start." + Show in folder.
- `revealError: 'ExportNotFound'` → "File not found" → **Open book**: from the library opens the reader with the popover
  open and the export section in view; from over the same book's reader (520 px tall, popover scrolls) the popover opens
  scrolled by 150 px with the section fully visible; toast gone; closing the popover keeps it closed; Back and in again → closed.
- First run with `importError: 'ModelChecksumMismatch'`: Import… → "Unpacked model folder…" → "Checking the folder…" →
  "This folder isn't a Lectrice voice model…" + "Pick another folder…" (no file copy).

**Not run:** the real Linux app. W2 was building Windows in this repo (its `winbuild.log` was being written minutes
before), and testing the new UI would need rebuilding `dist/` and the binary here. Worth a short real-app pass later:
folder import through the real dialog (and Cancel keeping the old copy), the rail ↔ toast move in the real window,
Show in folder failing (e.g. no file manager), and "Open book" from a deleted saved file.
