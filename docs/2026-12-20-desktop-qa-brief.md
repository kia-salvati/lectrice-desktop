# Desktop QA fixes: build brief for the UI parts (2026-12-20)

**For:** the Fable agent that writes the components. **Written by:** Opus. Everything is in the main repo checkout
`../lectrice-fix/frontend/src/` (branch `fix/desktop-qa`). Don't research, add options or decide UX. If something here
can't work, stop and say so.

The data side is done and not yours: hooks, commands, `utils/`, `api/`, `DesktopApp.tsx`, `DesktopCornerCard.tsx`,
`DesktopReaderExport.tsx`, `LibraryPage.tsx`, `DropZone.tsx`. They already import or pass what is listed below, so
`npx tsc -b` fails until your parts exist. Use the texts from the `utils/` functions as they are.

Look: only the existing tokens and classes (`styles/tokens.css`, `styles/controls.module.css`,
`desktop/styles/controls.module.css`); light and dark come with them. No new colours, no new dependency. Match the code
style around you: small arrow components, named props interface, comments only for intent that isn't obvious, no
inline styles.

## 1. Remove a book (the phone's approved flow, file 21 of `docs/android-logic`, as desktop controls)

**Decision:** a quiet bin button at the right end of every recent row, always visible; a question; a toast with Undo.

### 1.1 `components/RecentDocumentList/`
- New optional prop `onRemove?: (book: DocumentSummary) => void`. Without it (web) the rows look exactly as today.
- With it, each `<li>` is a row of two siblings: the existing link (takes all the width) and the button. The button is
  **not** inside the link. The border and spacing of the row stay as they are now and run under both.
- The button: `controls.iconButton` without border and background, 40 × 40, a new `TrashIcon` (outline bin, 18 px, stroke
  2, next to the others in `components/icons/icons.tsx`), colour `--fg2`, `--err-fg` on hover and focus. `aria-label` and
  `title`: `Remove “{title}” from library`. Vertically centred.
- Use `documentTitle(summary)` (`utils/documentTitle.ts`) for the title and `formatPages(count)` (`utils/numbers.ts`) in
  the meta line ("1 page · opened …").
- At 720 px width and at 200 % text the row still fits: the title wraps, the button keeps its size.

### 1.2 `desktop/components/BookRemoval/RemoveBookDialog.tsx`
Props `{ title: string; facts: BookRemovalFacts | null; onKeep: () => void; onRemove: (deleteExports: boolean) => void }`.
Built on `ModalDialog` (small, `showClose={false}`, `onClose={onKeep}`):
- Title: `Remove “{title}”?` Long titles wrap (`overflow-wrap: anywhere`).
- `const text = removalText(facts)` (`desktop/utils/bookRemoval.ts`): a paragraph `text.body`; a paragraph
  `text.unfinishedExport` when set; and when `text.keptExports` is set, a checkbox row, unchecked at first, labelled
  `deleteLabel`, with `note` under it in `desktop.muted`, aligned with the label's text.
- Footer: "Cancel" (`controls.button`) then "Remove" (`controls.button` + `desktop.dangerButton`), like `ConfirmDialog`.
  "Remove" is disabled until `facts` is there, so nobody confirms before the export question can appear.
- Keyboard focus starts on Cancel.

### 1.3 `desktop/components/BookRemoval/BookRemovedToast.tsx`
Props `{ title: string; railOpen: boolean; onUndo: () => void; onDismiss: () => void }`. Same card as
`CommandErrorToast` (reuses `ExportToast.module.css`): first line `Removed “{title}”` (no icon, not in the error colour) and
the ✕ (`aria-label="Dismiss"`); under it one `controls.button` "Undo". Announced with `useAnnounced(…, false)`.

## 2. A refused model file

### 2.1 `VoiceStrip`
- New prop `onDismiss: () => void`.
- Texts from `STRIP_TEXT[source]` (`desktop/utils/transferText.ts`): `underWay` for `verifying` (by its `source`; every
  other running state is a download), `stopped` for `failed`.
- A failed **import** has two buttons: "Details" and "Dismiss" (both `desktop.textButton`). A failed download keeps only
  "Details".

### 2.2 The setup page (`ModelSetup.tsx`, `transferParts.tsx`)
- `FirstRunPage`: when `setupNeedsWayBack(props.status)` (`desktop/utils/modelSetup.ts`), the header's `actions` holds a
  `controls.button` "Back to library" → `onGoToLibrary`. Escape does the same then: a `keydown` listener on `window`,
  ignored when `event.defaultPrevented` or while `document.querySelector('dialog:modal')`.
- `failedParts`: every failed **download** gets the existing `CancelButton` after its other buttons (it clears the
  failure and the column shows the choice again). Every failed **import** gets a `desktop.textButton` "Don't import" →
  `props.onCancel`, last.
- In the import's `ModelChecksumMismatch`: when `bundle` is not null the text is `brokenCopyText(bundle)`
  (`desktop/utils/importText.ts`) instead of `copy.notAModel`.

### 2.3 Settings → Voice model (`VoiceModelTab.tsx`)
- The same `brokenCopyText(bundle)` in the bundle's card for a failed import with `ModelChecksumMismatch`.
- A failed import (in a card, and in `UnmatchedImport`) gets a `desktop.textButton` "Dismiss" → `onCancel`, so the card
  shows its model again. In `UnmatchedImport` put the line and the button in a row that wraps.
- `ImportMenu` is told why it waits: its `title` while disabled is now a prop `busyTitle: string | undefined`. Pass
  `'Wait for the download to finish, or cancel it.'` while a download runs and `undefined` while an import is checked
  (its progress is right above, and a tooltip opened there outlived the dialog). Do the same in `ImportControl`.

## 3. Export panel (`DesktopExportPanel.tsx`)
New props: `missingSpace: DiskSpace | null`, `errorMessage: string | null`, `onPause`, `onContinue`.
- `IdleControls`: the help line is `exportChoicesText(props)` (`desktop/utils/exportPhase.ts`).
- `queued` and `running`: a `controls.button` "Pause" before "Cancel export".
- New phase `paused`: title line `Paused · {percent} %`, the same progress bar and the count line without a time left,
  then "Continue" (primary, `onContinue`, disabled while `!canStart`) and "Cancel export".
- New phase `noSpace`: `NoticeBox kind="error"` with `noSpaceText(props.missingSpace)`, then "Try again" (primary,
  `onStart`).
- `storageFull`: "Continue" calls `onContinue` (it keeps the export's own voice).
- `errorMessage`, when set, is a last line in `desktop.errorText` with `role="alert"`, in every phase.

## 4. Check before you hand back
From `frontend/`: `npx tsc -b`, `npm run lint`, `npm test`, all clean. Don't commit and don't touch other files.
