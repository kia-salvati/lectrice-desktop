# Fixes after the first black-box test of desktop 0.2.0 (2026-12-20)

Branch `fix/desktop-qa`, here and in the main repo, on top of `fix/model-download`. Cleaning bugs are another branch's
work. UI brief: `docs/2026-12-20-desktop-qa-brief.md`.

**This branch needs the main repo's `fix/desktop-qa`:** the shell forwards `AudioExporter::space_for`, which core v0.4.0
doesn't have. Until that is in a tagged core, build with `.cargo/config.toml` pointing at that checkout (and
`LECTRICE_MAIN_DIR`). `Cargo.lock` and the pins are unchanged.

## What changed

| Bug | Cause | Now |
|---|---|---|
| D1 refused model file | one text for downloads and imports; a refusal had no end; the error pushed the import button and itself out of a tab that shows no scrollbar; the button's tooltip outlived the dialog | "The voice model wasn't imported.", with Details and Dismiss; the setup page has "Back to library" and Escape; Settings scrolls to the refusal and the import button; no tooltip during an import |
| D2, D3 download texts | the branch had the lost connection and the server problem; 404 and 403 still shared one text with a server fault | a refused request (4xx) is its own step, with what to do |
| D4 cut-off model file | only size and SHA-256 were compared | a file that begins like a known archive is called an incomplete or damaged copy of that voice |
| L1 no way to remove a book | the core had it, the desktop didn't use it | see below |
| E2 too little space for an export | never measured | `StartAudioExport` measures through the exporter before any work and refuses with the needed and the free size |
| E3 no pause | the core had it, no route or button | Pause and Continue; the pause stays until Continue, also after a restart |
| K1 Space after a click | a clicked button keeps the focus and takes the Space | Space presses a button only when Tab moved the focus there |
| U1 "Choose another PDF" | it only reset the card | it opens the file dialog |
| U2 "1 pages", "voice · ·" | - | "1 page"; unknown parts are left out |

E1 is not a bug: the desktop exports M4B by design.

The space an export needs: 56 kB for each second of audio (the WAV parts and the finished file are there together while
they are joined) plus a tenth, at least 100 MB. An 8-hour book needs about 1.8 GB.

## Removing a book

The phone's rules (main repo `docs/android-logic/21-remove-from-library.md`) and the core's own use cases.
- **Choice made here, easy to change:** a bin button at the end of every recent book, always visible; a question; a toast
  with Undo for 8 seconds. No right-click menu and no Delete key.
- The question names the freed size and the unfinished export, and offers "Also delete its exported audiobook", off at
  first. Files saved outside Lectrice are never touched.
- Nothing is deleted before the 8 seconds are over. Removing a second book deletes the first at once. Quitting finishes
  the removal as it was asked. After a crash the next start deletes the book and keeps its audiobooks.
- A kept audiobook has no screen of its own on the desktop: it shows again in the export section when the same PDF is
  opened again. The question says so.

## Tests

- `book_removal/tests.rs` lists every file below the app's folders before and after: only the book's own files go, the
  other book, the models, the finished exports and a file saved outside stay; undo leaves every file as it was.
- Core: an export that doesn't fit is refused before it starts, a paused one continues; pause and resume routes.
- Installer: a cut, a longer and a changed copy; dismissing a refusal keeps a paused download; 404, 403 and 500 told apart.
- Page: the texts, the export phases, when the setup page needs a way back, and when Space belongs to a button.
- In the real window of the test AppImage, with its own data folder: every row of the table above.

## Not checked

- Nothing ran on Windows, and no phone was used.
- Space after a click, pausing, removing with Undo, the low-disk refusal and the 500, drop and stall downloads were
  checked on earlier builds of this branch; later ones changed only the 4xx text and the Settings scrolling.
