# D5c · Desktop UI build: UX1-A, UX2-C, UX3-C, UX4-A (Fable, 2026-10-25)

The user's picks (UX1 **A**, UX2 **C**, UX3 **C**, UX4 **A**, plus "Check again" instead of "restart Lectrice") built as
React components in the main repo's `frontend/` (branch `feature/desktop-support`, **not committed**). Built from
`docs/2026-10-24-desktop-ux-brief.md` and the options file `design/2026-10-24-desktop-ux-options.html`; no UX decisions of
my own. The hooks and the first-run gate are D5e (Opus): nothing mounts these components yet.

## What was built (all under `frontend/src/desktop/`, loaded lazily)

| Area | Files |
|---|---|
| Command interface + mock | `commands/types.ts` (`DesktopCommands`, DTOs), `commands/errors.ts` (`DesktopError`, `hasDesktopErrorName`), `commands/mock.ts` (`createMockDesktopCommands`) |
| UX1-A first run | `components/ModelSetup/` (`FirstRunPage` = library header + `ModelSetup` column, all states), `components/VoiceStrip/` (library strip: no voice / downloading / paused / failed), `components/NoVoiceRow/` (popover row "No voice yet." + "Get the voice…"), `components/SampleCard/` |
| UX2-C settings | `components/SettingsDialog/` (`SettingsDialog` with Voice model / About tabs, pill tabs ≤ 1000 px; `VoiceModelTab` with the two model cards, import, switch / delete / delete-refused dialogs; `SettingsButton` for the header), `hooks/useSettingsShortcut.ts` (Ctrl+, / Cmd+,) |
| UX3-C export | `components/ExportPanel/DesktopExportPanel.tsx` (M4B only, Save as… / Show in folder, ffmpeg help with **Check again**, cancel confirm), `components/ExportToast/` (ready / moving / saved / stopped; bottom-left, centred above the pill under 1100 px) |
| UX4-A about | `components/SettingsDialog/AboutTab.tsx` + `licenses.ts` (placeholder texts, MIT real) |
| Shared | `components/ModalDialog/` (native `<dialog>` + `showModal()`, `ConfirmDialog`), `NoticeBox/`, `ProgressBar/`, `CommandRow/` (Copy → Copied, selects the text if the clipboard refuses), `PathText/` (middle ellipsis), `icons.tsx` (gear, ↗, info, warning), `styles/controls.module.css` (text button, danger, ok, muted…), `styles/desktop.css` (no visible scrollbars, desktop build only), `hooks/useCopyFeedback.ts` |
| Pure helpers | `utils/format.ts` (MB / GB / progress / speed / "about 2 min left" / retry countdown / folder name / version line), `utils/modelSetup.ts` (`installPhase`, `installNeedsBytes`, `smallerThatFits`, `isTransferBusy`), `utils/exportPhase.ts` (`desktopExportPhase`) |
| Entry | `ui.ts`: the exports `platform.desktop.loadUi()` resolves to |

Web files touched (small, all needed by the desktop wiring):
- `src/platform/types.ts`: `Platform.desktop: DesktopShell | null` (`{ commands, loadUi }`); `web.ts` sets `null`; `desktop.ts` wires the
  mock commands and `loadUi: () => import('../desktop/ui')`.
- `src/components/LibraryHeader/` extracted from `LibraryPage` (second use: the first-run page); `LibraryPage` gets `headerActions?`
  and `notice?` slots.
- `PlayerPopover`: `noVoiceNotice?` (shown instead of the Voice menu) and `extraActions?` (after "Open another PDF…").
- `icons.tsx`: `Icon` exported. `types/errors.ts`: `DesktopErrorName`.
- Tests: `tests/desktop.test.ts` (formatting, the mock's download / pause / resume / no-space / import / delete-refused / save flows,
  the export phase mapping), `tests/platform.test.ts` (web has no shell).

## Checks

| Check | Result |
|---|---|
| `npx tsc -b` | ok |
| `npm run lint` (oxlint) | ok, no warnings |
| `npm test` | 29 passed |
| `npm run build` (web) | ok; `grep -rlE "tauri\|__TAURI\|convertFileSrc\|lectrice:\|Voice setup\|Export audiobook\|kokoro-en-v1_0" dist/` finds nothing; one JS chunk |
| `vite build --mode desktop` | ok; `ui-*.js` (39 kB) + `ui-*.css` hold the desktop screens, `desktop-*.js` the platform; the main chunk has none of them |
| Headless Chrome (network blocked: `--host-resolver-rules="MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"`, nothing downloaded) | 41 screenshots of the built components, no console errors on the screens checked (first run, reader without a voice, settings, about, export done, both confirm dialogs) |

Screenshots: `design/screens/built-*.png`, named after the mockup's (`desktop-*.png`) so they sit side by side:
UX1 `built-ux1-a-{choose,selected,downloading,paused,offline,failed-checksum,ready,import-wrong,engine-failed,library-downloading,
library-no-voice}-light`, `-downloading-dark`, `-no-space-dark`, `-ready-dark-900`, `-library-paused-dark`, `-reader-no-voice-dark`;
UX2 `built-ux2-c-{normal,no-space,confirm-switch}-light`, `-downloading-light-900`, `-{both-installed,switching,confirm-delete}-dark`;
UX3 `built-ux3-a-{idle,confirm-cancel,done,saved,ffmpeg-missing,disk-full,waiting-model}-light`, `-running-dark`,
`-ffmpeg-missing-dark-900`, `-saved-light-win`, `-export-broken-light-win`, `built-ux3-c-toast-{ready,stopped}-light`,
`-toast-narrow-dark-900`; UX4 `built-ux4-a-about-light`, `-about-light-900`, `-about-light-win`, `-license-open-dark`.
The built shots are the window's content area (1280×764 / 900×664): the mockup's fake title bar is not part of the app.
Dark = Chrome's `--force-dark-mode` (the app follows `prefers-color-scheme`).

The screenshot harness (a scratch Vite app that mounts the components with fixed states over the mock API, Windows via
`os=win`) lives only in the session scratchpad; nothing of it is in either repo.

## The interface D5e must implement (`frontend/src/desktop/commands/types.ts`)

```ts
interface DesktopCommands {
  appInfo(): Promise<AppInfo>;                       // { appVersion, coreVersion, os: 'linux' | 'windows', arch }
  modelStatus(): Promise<ModelStatus>;               // { bundles, engine, transfer, freeBytes }
  onModelStatus(listener): () => void;               // the `model-download` event, ≤ 4/s; returns unsubscribe
  modelDownloadStart(bundleId): Promise<void>;       // start, resume, retry, "Try now"
  modelDownloadPause(): Promise<void>;
  modelDownloadCancel(): Promise<void>;
  modelImport(): Promise<void>;                      // native dialog on the Rust side; progress via onModelStatus
  modelActivate(bundleId): Promise<void>;            // switch; also the retry after engine 'failed'
  modelDelete(bundleId): Promise<void>;              // rejects DesktopError 'ModelInUse'
  exportSaveAs(exportId): Promise<SaveAsResult>;     // { outcome: 'saved', path } | { outcome: 'cancelled' }; rejects 'StorageFull' | 'SaveFailed'
  exportReveal(exportId): Promise<void>;             // rejects 'ExportFileMissing'
  exportAvailability(): Promise<ExportAvailability>; // { available: true } | { available: false, reason: 'ffmpegMissing' | 'ffmpegCannotMakeM4b' | 'bundledFfmpegMissing' }
  openLink(linkId: 'releases' | 'source' | 'modelDownloads' | 'thirdPartyLicenses'): Promise<void>;
}
```

`ModelStatus.transfer` is a union: `none` · `starting` · `downloading { doneBytes, totalBytes, bytesPerSecond | null }` ·
`retrying` (first damaged part) · `paused` · `waitingForNetwork { retryInSeconds }` · `verifying { bundleId | null, source:
'download' | 'import', stage: 'checking' | 'unpacking' }` · `failed { bundleId | null, source, error: 'ModelDownloadFailed' |
'ModelChecksumMismatch' | 'StorageFull' | 'FileUnreadable' }`. `engine`: `missing | loading | ready | failed`. Sizes are bytes;
the UI formats them. Every rejection is a `DesktopError { name: DesktopErrorName, code, message }`.

How the components expect to be driven (props, all presentational):
- `FirstRunPage` / `ModelSetup`: `status`, `selectedBundleId`, `onSelect`, `onDownload(id)`, `onPause`, `onCancel`, `onImport`,
  `onNotNow`, `onGoToLibrary`, `onOpenPdf`, `onRetryEngine`, `onDownloadAgain`, `onOpenLink`, `voiceLabel`
  ("Heart · American English"), `sample: 'idle' | 'loading' | 'playing' | 'engineLoading'`, `onToggleSample`.
- `VoiceStrip`: `status`, `onGetVoice`, `onResume`, `onDetails`. `NoVoiceRow`: `onGetVoice`.
- `SettingsDialog`: `initialTab`, `onClose`, `modelTab` = `<VoiceModelTab status exportingBookTitle refusedDelete
  onDismissRefusedDelete onDownload onPause onCancel onActivate onDelete onImport/>`, `aboutTab` = `<AboutTab info onOpenLink/>`.
  `SettingsButton onOpen`; `useSettingsShortcut(onOpen)`.
- `DesktopExportPanel`: `phase` (from `desktopExportPhase(job, isStarting, save, exportAvailable)`), `unavailableReason`,
  `isCheckingExporter`, `onCheckAgain`, `voiceName`, `modelName`, `readSkipped`, `durationText`, `fileVoiceName`, `fileBytes`,
  `sentencesDone`, `sentencesTotal`, `timeLeftText`, `savedPath` (= `job.location.uri` when `shared`), `saveFailedStorageFull`,
  `canStart`, `onStart` (also Continue / Start again / Export again), `onCancel`, `onSaveAs`, `onReveal`.
- `ExportToast`: `{ kind: 'ready' | 'moving' | 'saved' | 'stopped', bookTitle, durationText | reasonText, path, … }`.
- `LibraryPage headerActions / notice`, `PlayerPopover noVoiceNotice / extraActions`: the slots the gate fills on desktop.

## Where the brief was silent, and what I did

- **"Check again" copy** (user's change): "Install it, then check again." / "…standard ffmpeg package, then check again." with a
  secondary **Check again** button (disabled, "Checking…" while it runs). The Windows "part of Lectrice is missing" box has no
  button (reinstalling is the fix). Needs a Tauri command that re-runs the ffmpeg check (`exportAvailability()` above; D6).
- **"Moving to Music…"**: the native dialog and the move are one command, so the folder isn't known until the move ends; the
  panel and the toast say **"Moving…"** while it runs. "Saved to Music" uses the last folder of the returned path.
- **Layout**: everything desktop-only lives in `src/desktop/` (not `src/components/…` as the plan said) so the boundary that
  keeps the web bundle clean is one folder; `ui.ts` is the only entry.
- **`percentOf` rounds** (142/350 → 41 %, 2,914/6,940 → 42 %), like the brief's numbers.
- **Import without a matched bundle** (hash not yet checked, or wrong file) has no card in the settings tab; its line shows
  under the cards. In the first-run column the import states have no heading (as in D5b).
- **No-space box without a bundle** (StorageFull before the import's hash matched) says only "Not enough space on this drive.
  Free up space, then try again." (the model-specific sentence needs sizes).
- **Engine `missing` with a bundle installed** shows the engine-failed state ("Try again" = activate), the only recoverable reading.
- **Export `paused` for a reason other than a full disk** shows as `failed` ("Start again"), as the web mapper does.
- **Ready strip in the library**: option A's table has no "voice is ready" strip, so `VoiceStrip` renders nothing once a
  bundle is installed (D5b's extra `library-ready` strip was option C's).
- **About tab**: `OTHER_PACKAGE_COUNT = 312` and the license texts are placeholders for D7; the FFmpeg row and credit follow
  `info.os`.
- **Dialog focus ring**: `showModal()` focuses the ✕ first, so a keyboard-opened dialog shows the focus outline there (the
  mockup had no ring). Native behaviour, left as is.
- **Mock commands**: happy paths only (download with pause/resume/cancel, storage check, import of the Smaller bundle,
  activate, delete refused for `bundleUsedByExport`, save as, availability from options). Offline / damaged-part / engine
  failure are not simulated; the gallery fed those states directly.

## Gaps for D5e / D6

- Nothing renders these components yet: the first-run gate, `useModelSetup` (status subscription, "Not now" memory, the sample
  player via `GET /api/voices/{id}/sample`), `useExportSave`, the toast's export-of-any-book source, and the reader's
  "No voice installed" / "Getting the voice · 41 %" pill status (compose `statusParts` with `playerState: 'engineFailed'`).
- `platform.desktop.commands` is the mock until the Tauri adapter replaces it in `src/platform/desktop.ts`.
- The toast sits bottom-left; with the chapters rail open (≥ 1200 px) it overlaps the rail's bottom. Not in the brief.
- "about 8 h of audio" (idle) vs "8 h 10 min" (done): both come from one `durationText` prop; pass a coarser text for idle if wanted.
