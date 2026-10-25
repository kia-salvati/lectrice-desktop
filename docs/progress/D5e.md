# D5e · Desktop UI wired to the real shell (Opus, 2026-10-25)

Fable's D5c components (UX1-A, UX2-C, UX3-C, UX4-A) now run against the real Tauri commands. Main repo
`frontend/` on `feature/desktop-support`; nothing committed or pushed. No visual changes (one state-only change below).
Export wiring (Save as, Show in folder, Check again, the toast's source) is in `D6.md`.

## What changed (main repo `frontend/`)

| Area | Files |
|---|---|
| Tauri adapter | `src/desktop/commands/tauri.ts` (`createTauriDesktopCommands`: `invoke`, one `listen('model-status')` registered when the page loads, rejections → `DesktopError`), `src/desktop/commands/wire.ts` (the shell's DTOs and the pure mapping to the UI types; tested without Tauri). `src/platform/desktop.ts` uses the adapter; the mock (`commands/mock.ts`) stays for tests and the gallery. |
| Interface reconciled with D4 | `commands/types.ts`: event `model-status`; `modelImport(kind: 'archive' \| 'folder')`; `modelDelete` → `{ deleted, blockingExports }` (no `ModelInUse` error); new `modelSetupDismiss()`, `exportList()`; `ModelStatus.setupDismissed`, `freeBytes: number \| null`; `ModelBundle.usedByExports`. `types/errors.ts`: `DesktopErrorName` = the core registry's names (the shell-only names `ModelInUse`, `ExportFileMissing`, `SaveFailed` are gone: the shell answers `ExportNotFound` and `StorageFailed`, one registry). |
| Mapping rules (`wire.ts`) | `downloading` + `retrying` → `retrying`; `checking`/`unpacking` → `verifying`; `noSpace` → `failed` + `StorageFull` (and its `freeBytes` when the overall number is unknown); a failure name with no line of its own (`StorageFailed`, `Internal`) → `ModelDownloadFailed` (download) / `FileUnreadable` (import); export problem → `ffmpegMissing` / `ffmpegCannotMakeM4b`, on Windows a missing/unrunnable bundled ffmpeg → `bundledFfmpegMissing`. |
| Hooks | `src/desktop/hooks/useModelSetup.ts` (status: one `model_status` read, then the event; an event that came first wins; actions; refused delete), `useVoiceSample.ts` (default voice label "Heart · American English" from `/api/voices`, sample from the new `GET /api/voices/{id}/sample` client call). |
| Mounting | `src/desktop/DesktopApp.tsx` (the desktop app: routes + first-run gate + settings + toast), `src/desktop/ui.ts` now exports only `DesktopApp`; `src/App.tsx` lazy-loads it on desktop (`platform.desktop.loadUi()`), the web keeps its own route switch. |
| Web slots (no visual change on the web) | `pages/ReaderPage/readerShell.ts` (`ReaderShell`: export panel, no-voice row, extra actions, pill text), `ReaderPage`/`ReaderScreen` take an optional `shell`; `LibraryPage` takes `fileToImport` + `onFileTaken` (the first-run "Open a PDF…"); `api/contract.ts` + `api/voices.ts` + mock: `getVoiceSample`. |
| Utils | `desktop/utils/voiceStatus.ts` (pill text), `format.ts` (+ `formatDuration`, `m4bSeconds`; `formatApproxTimeLeft` reuses it). |
| Tests | `tests/desktop.test.ts`: the mock's new results, the wire mapping (status, transfers, no space, fallback names), export availability per OS, rejections → `DesktopError`, the pill text. |

What is mounted where:
- **First-run gate (UX1-A):** shown once the first status arrives when the engine isn't `ready`/`loading`, unless "Not now"
  was chosen **and** no bundle is installed (a broken install still opens the setup's "couldn't start" state). After
  that only the user opens/closes it: "Not now, just read" (`model_setup_dismiss`, kept across restarts), "Go to
  library", "Meanwhile, open a PDF", the strip's "Get the voice"/"Details", the popover's "Get the voice…". "Try again"
  = `model_activate`, "Download again" = `model_download_start` of the active bundle. "Open a PDF…" opens the file
  chooser straight from the click (a hidden input in `DesktopApp`) and hands the file to the library's import.
- **Settings dialog (UX2-C + UX4-A):** the library header's gear, "Settings…" in the pill popover (after "Open another
  PDF…"), Ctrl+,. The switch question uses the active bundle's `usedByExports[0].title`; a refused delete shows the
  "An export uses this model" box.
- **Library voice strip** and the **pill**: "No voice installed" / "Getting the voice · 41 %" (or "Getting the voice"
  before a number); while there is no voice the web's "Speech engine failed…" banner is hidden. The popover's Voice row
  becomes "No voice yet. Get the voice…".
- **Engine changes:** the reader is keyed by the engine state + active bundle, so a reader opened before the voice was
  ready asks for health and voices again (playback restarts from the saved position).

State-only change to a Fable component: `ModelSetup` hides "Free space on this drive" when the shell can't tell
(`freeBytes: null`); the no-space lines read the number from the refusal.

## Checks

| Check | Result |
|---|---|
| `npx tsc -b`, `npm run lint` (oxlint) | ok, no warnings |
| `npm test` | 35 passed (was 29) |
| `npm run build` (web) | ok; `grep -rlE "tauri\|__TAURI\|convertFileSrc\|lectrice:\|Voice setup\|Export audiobook\|kokoro-en-v1_0\|model-status\|export_save_as" dist/` finds nothing |
| `vite build --mode desktop` | ok (`ui-*.js` 49 kB holds the desktop app) |
| Web app against `lectrice-api` (scratch data dir, headless Chrome, network blocked) | library renders from the real API ("No documents yet…", no Settings button); an invented PDF opens in the reader (Play, Chapters, More controls) |
| Real app, end to end | see `D6.md` (scratch `XDG_*`, private session bus); covers first run → import → ready → sample → library → settings (gear, Ctrl+, , About) → reader, and "Not now" → reader without a voice → second launch |

## Needs a human at the screen
- The native file dialog of "Import from file…" (the e2e imported through the same `VoiceModels::import` call instead).
- How the screens look in the real window (the e2e checked text and behaviour, not pixels).
- The sample actually being heard (the e2e saw the button go playing → idle).

## Left / for the user
- **Folder import has no button.** The shell imports an unpacked folder (`model_import { kind: 'folder' }`, used by the
  e2e), but UX1/UX2 only have "Import from file…" (archive). If wanted: a design item ("Import a model folder…").
- The gate rule differs slightly from the D4 contract's note: `setupDismissed` only skips the setup while no bundle is
  installed (a dismissed user whose installed model fails to load still sees the "couldn't start" screen).
- `licenses.ts` placeholders and `OTHER_PACKAGE_COUNT` stay for D7; `open_link('thirdPartyLicenses')` points at the
  repository's License section until D7 bundles the generated list.
