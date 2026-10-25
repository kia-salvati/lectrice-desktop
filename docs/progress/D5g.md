# D5g · S1-A, S2-B, S3-A built into the desktop UI (Fable, 2026-10-25)

The user's picks from `docs/2026-10-25-desktop-ux-small-brief.md` (S1 **A** import menu, S2 **B** error-title toasts,
S3 **A** toast above the pill while the rail is open) built as React components in the main repo's
`frontend/src/desktop/` (branch `feature/desktop-support`, **not committed**). Markup and CSS follow the mockup
`design/2026-10-24-desktop-ux-options.html` (D5f). No UX decisions of my own; the literal readings are listed at the end.
The state plumbing (which import kind was asked for, reveal failures, the rail state) is left to the Opus step: see
"What Opus must wire".

## What changed (`frontend/src/desktop/`)

| File | Change |
|---|---|
| `components/ImportMenu/ImportMenu.tsx` + `.module.css` (new) | S1-A menu button: text-button style + the app's `ChevronIcon` rotated down (16 px, `.25rem` gap), `aria-haspopup="menu"`, `aria-expanded`; `role="menu"` with two `role="menuitem"` buttons "Model file (.tar.bz2)…" / "Unpacked model folder…" (bg, 1px line, radius 10px, padding .35rem, min-width 15rem; items 2.25rem, .4rem .65rem, radius 6px, .875rem fg, hover/focus bg2). `position: fixed`, placed under the button with the left edges aligned and a 4 px gap, above it when the window has no room below (so a dialog's `overflow: hidden` never clips it). Keyboard: Enter/Space/↓ open and focus the first item, ↑/↓ wrap, Home/End, Escape closes and returns focus to the button (and is stopped so the settings `<dialog>` doesn't take it as cancel), Tab closes and moves on, click outside closes, a pick closes and returns focus to the button. Disabled state carries the title "Wait for the download to finish, or cancel it." Props: `label`, `disabled`, `onImport(kind)`. |
| `config.ts` | `IMPORT_FOLDER_NAMES`, `IMPORT_FILE_NAMES` built from them, and `IMPORT_TEXT: Record<ModelImportKind, …>` with the per-kind copy: checking / unpacking-or-copying / not-a-model / unreadable / "Pick another file…" vs "Pick another folder…" (the brief's §2 words). |
| `components/ModelSetup/ModelSetup.tsx` | `onImport: (kind) => void`, new prop `importKind`. "Import from file…" → `<ImportMenu label="Import…">` in the choosing row and the "damaged twice" state; the downloading row shows it disabled between Cancel and "Meanwhile, open a PDF" (the brief's `busy`). Verifying and failed import states read `IMPORT_TEXT[importKind]`: "Checking the folder…", "Copying the voice files…", the folder err boxes, "Pick another folder…" + "Where do I get it?". File states unchanged. |
| `components/SettingsDialog/VoiceModelTab.tsx` | Same two props; the button under the cards is `<ImportMenu label="Import a model…">` (disabled while a transfer runs); `UnmatchedImport` and the card's `TransferState` use the per-kind copy. |
| `components/ExportToast/ExportToast.tsx` + `.module.css` | S2-B kinds `saveFailed { storageFull }` ("Couldn't save" / "Not enough space there" · "{book} is still in Lectrice. Try another folder/drive." · Save as… / Show in folder / ✕), `fileGone` ("File not found" · "{book}: the file was moved or deleted." · Open book / ✕), `revealFailed` ("Couldn't open the folder" · "{book} · your file manager didn't start." · Show in folder / ✕). Error titles share the "Export stopped" look (`WarningIcon`, err-fg, 600; class `.stopped` → `.error`). S3-A: new required prop `railOpen`; `.railOpen` = the narrow-window placement (`left: 50%; translateX(-50%); bottom: 5rem`). Width stays 22rem; every error state has ✕; the text stays inside the toast's `role="status"`. |
| `DesktopExportToast.tsx` | Maps the save state the hook already keeps: `failed` → `saveFailed`, `fileGone` → `fileGone`; `railOpen` passed through. |
| `DesktopApp.tsx` | `onImport={setup.importModel}` (the kind now comes from the menu); **placeholders** `importKind="archive"` (twice) and `railOpen={false}` until the hooks feed them (comment on the component). |
| `commands/mock.ts` | Options `importError` (`ModelChecksumMismatch` \| `FileUnreadable`: the import fails after its check, `source: 'import'`, no bundle), `saveAsError` (`StorageFull` \| `StorageFailed`), `revealError` (`ExportNotFound` \| `Internal`, the names the shell uses); rejections are `DesktopError`s with the registry's codes. |
| `tests/desktop.test.ts` | One test for the three failures. |

Nothing in `backend/`, `api/documents.ts`, `package.json` versions, `commands/tauri.ts` or `wire.ts`.

## Checks

| Check | Result |
|---|---|
| `npx tsc -b`, `npx oxlint` | ok, no warnings |
| `npm test` | 36 passed (was 35) |
| `npm run build` (web) | ok; `grep -rlE "tauri\|__TAURI\|convertFileSrc\|lectrice:\|Voice setup\|Export audiobook\|kokoro-en-v1_0\|model-status\|export_save_as\|Unpacked model folder\|Couldn't open the folder" dist/` finds nothing |
| `vite build --mode desktop` | ok (`ui-*.js` 52 kB holds the desktop screens) |
| Headless Chrome (network blocked except 127.0.0.1, serving a scratch build) | 23 screenshots; zero console errors on every screen; the menu's keyboard contract verified on the first-run screen and inside the settings dialog (Enter/Space/↓ open + first item focused, ↑/↓ wrap, Home/End, Escape → button with the dialog still open, Tab → next control, click outside, pick → button; disabled + title in the `busy` state) |

Screenshots (`design/screens/built-small-*.png`, content area 1280×764 / 1200×764 / 900×664, Linux unless `-win`, dark =
emulated `prefers-color-scheme`), next to the mockup's `desktop-small-*.png`:

- S1: `s1-a-choose-light`, `s1-a-menu-open-light`, `s1-a-menu-open-light-win`, `s1-a-settings-menu-open-dark`,
  `s1-a-folder-checking-light`, `s1-a-folder-copying-light`, `s1-a-folder-wrong-light`, `s1-a-folder-unreadable-light`,
  `s1-a-busy-dark`, `s1-a-settings-folder-wrong-light`, `s1-a-settings-folder-copying-light` (extra: the Smaller card
  while a matched folder import copies).
- S2: `s2-b-save-failed-light`, `s2-b-save-failed-light-win`, `s2-b-save-no-space-light`, `s2-b-file-gone-dark`,
  `s2-b-saved-file-gone-light`, `s2-b-reveal-failed-light`, `s2-b-narrow-save-failed-dark-900`.
- S3: `s3-a-rail-ready-light`, `s3-a-rail-ready-dark-1200`, `s3-a-rail-stopped-light`, `s3-a-rail-saved-light` (extra),
  `s3-a-rail-closed-light`.

Measured at 1280 and 1200 with the rail open: toast 22rem centred on the window (x 464–816 at 1280, 424–776 at 1200),
bottom 5rem above the window's edge, clear of the rail (0–272) and the pill; rail closed: bottom-left as before. The
`-win` shots differ from Linux only where the app does (no title bar is part of the app; nothing OS-specific is on
these two screens).

The harness (a scratch Vite page that mounts the components with fixed states over the mock API, the D5f CDP driver)
lives only in the session scratchpad.

## What Opus must wire (props and state)

- **`importKind: ModelImportKind`** on `FirstRunPage`/`ModelSetup` and `VoiceModelTab` (now `"archive"` in
  `DesktopApp`): the kind the last `modelImport(kind)` asked for, kept in `useModelSetup` (the shell's status says
  `source: 'import'` for both). `onImport` already receives the kind from the menu and from "Pick another file/folder…".
- **`railOpen: boolean`** on `DesktopExportToast` → `ExportToast` (now `false` in `DesktopApp`): the reader's
  `chapters.railShown` (`useChaptersPanel`), which lives inside `ReaderScreen`; it needs a way out, e.g. a
  `ReaderShell` callback, and must be `false` on the library.
- **`revealFailed`**: `ExportToast kind="revealFailed"` exists, but `useExportSaves` only logs a failed `exportReveal`
  that isn't `ExportNotFound`; add a save-state variant (and its `DesktopExportToast` case, plus the panel's phase if the
  panel should show it) so the toast says "Couldn't open the folder". `saveFailed` and `fileGone` are already mapped from
  the hook's `failed` / `fileGone` entries.
- **"Open book" from `fileGone`**: today `onOpenBook` opens the reader; the brief also wants the popover open on the
  export section (where "Export again" is), which needs reader state the shell doesn't expose yet.
- The mock's `importError` / `saveAsError` / `revealError` options exist for tests and the gallery.

## Where the brief was silent, and what I did (literal readings)

- **`busy` placement**: as in the D5f mockup, the disabled menu button sits in the downloading row "Cancel · Import… ▾ ·
  Meanwhile, open a PDF"; the other transfer states (starting, paused, offline, retrying) keep their rows unchanged.
- **Menu focus on open**: the first item is focused on a mouse open too (the mockup did this; the brief specifies the
  keyboard opens). The focus background is `bg2`, as the mockup's.
- **Tab from the menu** returns focus to the button first and lets the Tab move on from there, so focus never lands on
  a removed element.
- **A pick returns focus to the button** before the native dialog opens on the Rust side.
- **Menu placement** is measured once on open (no re-placement on scroll or resize; a click elsewhere closes it).
- **Folder copy for a matched import**: `stage: 'unpacking'` with `importKind: 'folder'` reads "Copying the voice
  files…" in both the first-run column and the settings card; the shell reports copying as its unpacking stage.
- **`FileUnreadable` after a download** (the wire maps unknown download failures to it) keeps the "download failed" copy;
  only `source: 'import'` uses the file/folder lines.
- **`revealFailed` toast** shows a plain "Show in folder" only (no "Save as…"), as the brief's table lists.
- **`saved-file-gone`** uses the same `fileGone` kind and copy as `file-gone`, as the brief says.
- **No extra `role="alert"`**: the error line sits in the toast's existing `role="status"`.
- **The `.railOpen` rule duplicates the ≤ 1100 px media query** (three declarations) rather than restructuring the CSS.
- **Mock error names**: `revealError` offers `Internal` for "file manager didn't start" because that's what the shell's
  `export_reveal` returns (`commands/export.rs`), not `StorageFailed`.
