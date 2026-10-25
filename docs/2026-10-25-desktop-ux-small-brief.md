# Lectrice Desktop: three small UI gaps (options brief, 2026-10-25)

Status: **options + recommendations for the user; build instructions for Fable.** Opus wrote this. Fable builds §5 and
makes no design decisions of its own. Where this brief is silent, copy the built components
(`../lectrice/frontend/src/desktop/`) and the approved brief `docs/2026-10-24-desktop-ux-brief.md` (§10 tokens and
components, §13 faked interactions), and say so in the progress note.

The gaps were found while wiring the app (`docs/progress/D5c.md`, `D5e.md`, `D6.md`):

| Gap | What's wrong today |
|---|---|
| S1 Import a folder | The shell can import an unpacked model folder (`model_import { kind: 'folder' }`), but the UI only offers "Import from file…" (a `.tar.bz2`). Native file dialogs can't pick a file *or* a folder in one go, so the folder needs its own entry. |
| S2 Toast errors | After a failed Save as (disk full, no permission) or Show in folder on a missing file, the "ready" toast silently goes back to "ready". Only the reader's panel shows the error, and only for the open book. |
| S3 Toast vs rail | The toast sits bottom-left; with the chapters rail open (window ≥ 1200 px, rail `17rem` on the left) it covers the rail's last rows. |

## 1. Summary

| Gap | Options | My pick | Why, in one line |
|---|---|---|---|
| S1 | A one "Import…" button with a small menu · B a second, quieter "Import a folder…" link | **A** | adds no text to the calm first-run screen; importing is rare, so one extra click is fine |
| S2 | A an error box inside the toast · B an error title, like "Export stopped" | **B** | same pattern as the toast's existing "Export stopped"; smaller, no box inside a box |
| S3 | A above the pill (the narrow-window place) when the rail is open · B docked in the rail's foot | **A** | one placement already built and tested; never touches the rail or the pill at any width |

Design words: a **menu button** is a button that opens a short list of choices under it (like "Open ▾" in many
desktop apps); it closes on a pick, a click elsewhere or Escape.

## 2. S1 · Import an unpacked model folder

Who needs it: someone who already has the unpacked sherpa-onnx bundle (unpacked it by hand, or copied it from another
computer). Rare, so it must not add weight to the first-run screen. Lectrice **copies** the folder's files; the user's
folder is left as it is.

### Option A · "Import… menu" (recommended)

The import text button becomes a **menu button** with a down chevron. Clicking opens a 2-item menu:
"Model file (.tar.bz2)…" · "Unpacked model folder…". Each opens the matching native dialog.
- UX1 (first run, choosing): the row reads **"Import… ▾" · "Not now, just read"**. The same menu replaces
  "Import from file…" in the "damaged twice" state.
- UX2 (Voice model tab): **"Import a model… ▾"** under the cards, then the muted "Both models have the same 28 English
  voices." as today.
- Why: no new visible text; the screen stays as approved. Against: the common case (file) is one click more.

### Option B · "Quiet folder link"

Both entries visible, the folder one quieter.
- UX1: the row stays "Import from file…" · "Not now, just read"; under it one centred muted line (.8125rem `fg2`):
  "Already unpacked it? " + inline text button **"Import a folder…"**.
- UX2: one row of two text buttons, **"Import a model from file…" · "Import a model folder…"**, then the muted line.
- Why: no menu to learn, each choice is one click. Against: one more line on the first-run screen, for a rare case.

### States (both options; same copy)

| State | Copy | Buttons |
|---|---|---|
| Folder: checking | "Checking the folder…" (indeterminate bar) | — |
| Folder: copying | "Copying the voice files…" (indeterminate bar) | — |
| Folder: wrong | err box "This folder isn't a Lectrice voice model. Pick the unpacked kokoro-multi-lang-v1_0 or kokoro-int8-multi-lang-v1_0 folder." | primary "Pick another folder…" · text link "Where do I get it?" |
| Folder: unreadable | err box "This folder couldn't be opened." | primary "Pick another folder…" |
| Folder: no space | the existing no-space box (unchanged) | as today |
| During a download | the import control disabled, title "Wait for the download to finish, or cancel it." (A: the menu button; B: both entries) | — |
| Then | the existing "The voice is ready" / card "In use" states | — |

The file states ("Checking the file…", "This file isn't a Lectrice voice model…", "Pick another file…") stay as they
are. Wiring note for Opus (not Fable): the shell's status says `source: 'import'` for both kinds, so the UI remembers
which kind it asked for to pick "file" or "folder" copy; no shell change.

## 3. S2 · Error states for the "ready" toast

The toast must say what went wrong, keep the user's way forward, and stay until dismissed or acted on (as today). The
panel and the toast share one state, so the reader's panel shows its existing error at the same time.

### Option A · "Error box inside the toast"

Title and book line stay; an err box (the panel's exact copy) appears under the book line; buttons stay.

| State | Title | Body | Buttons |
|---|---|---|---|
| Save failed | ✓ "Audiobook ready" | book line + err box "Couldn't save there. The file is still in Lectrice." | primary "Save as…" · "Show in folder" · ✕ |
| Save failed: no space | ✓ "Audiobook ready" | book line + err box "There isn't enough space on that drive. The file is still in Lectrice." | same |
| File gone (from ready or saved) | ⚠ "File not found" (err-fg) | err box "The file isn't there any more. It may have been moved or deleted." | "Open book" · ✕ |
| File manager didn't open | ✓ title as before | book line + err box "Couldn't open the folder." | "Show in folder" · ✕ |

### Option B · "Error title" (recommended)

Like the existing "Export stopped" toast: warning icon + err-fg title, one plain line, the next step.

| State | Title (⚠, err-fg) | Line (`fg`) | Buttons |
|---|---|---|---|
| Save failed | "Couldn't save" | "Designing Calm Software is still in Lectrice. Try another folder." | primary "Save as…" · "Show in folder" · ✕ |
| Save failed: no space | "Not enough space there" | "Designing Calm Software is still in Lectrice. Try another drive." | primary "Save as…" · "Show in folder" · ✕ |
| File gone (from ready or saved) | "File not found" | "Designing Calm Software: the file was moved or deleted." | "Open book" · ✕ |
| File manager didn't open | "Couldn't open the folder" | "Designing Calm Software · your file manager didn't start." | "Show in folder" · ✕ |

Both options: "Save as…" again → "Moving…" → "Saved to Music" as today (the error clears when the user acts).
"Open book" opens that book's reader with the popover on the export section (where "Export again" is). Cancelling
the native dialog is not an error (nothing changes). The error text goes into the toast's existing `role="status"`
region so screen readers hear it.

## 4. S3 · Where the toast sits when the chapters rail is open

Facts: the rail is fixed on the left, `17rem` wide, full height, only at ≥ 1200 px; the pill is centred on the
**window** (`left: 50%`) at the bottom; under 1100 px the toast already sits centred above the pill (`bottom: 5rem`).
The library has no rail, so the library toast stays bottom-left.

### Option A · "Above the pill" (recommended)

While the rail is open, the toast uses the narrow-window placement: centred on the window (the pill's axis),
`bottom: 5rem`, `22rem` wide. Rail closed → back to bottom-left. Toggling the rail moves the toast at once (no
animation); its state stays.
- Why: one rule we already have; clear of the rail and the pill at every width. Against: covers a few lines of the
  reading text just above the pill (as in narrow windows today); it's dismissible.

### Option B · "In the rail's foot"

While the rail is open, the toast docks at the bottom of the rail: `left: .75rem`, `bottom: .75rem`,
width `calc(var(--rail-width) - 1.5rem)` (15.5rem); the rail's list gets extra bottom padding equal to the toast's height
so its last rows can scroll clear.
- Why: never covers the reading text or the pill. Against: narrow (titles wrap, the two buttons barely fit); it looks
  like part of *this* book's chapter list although it may be about another book.

## 5. Build instructions for Fable

### 5.1 The file

**Add to the existing file** `design/2026-10-24-desktop-ux-options.html`
(not a new file): it already has the window frame, library, reader, popover, settings dialog, toast, fake dialogs and
the hash. Do not change any existing item, state or screenshot.
- Item tabs: after **UX4** add a thin gap, then **S1 · S2 · S3** (`title` = the gap's name from §1). Option tabs for
  S items: **A · B**; B is "Recommended" for S2, A for S1 and S3.
- Hash: `ux=s1|s2|s3`, e.g. `#ux=s2&opt=b&state=save-failed&size=1280&theme=light&os=linux&fit=0&shot=1`.
- A `<details>` note per option with its description and "Why/Against" from §2–§4 (copy the text).
- **Size** control: add **1200×800** (needed for S3: the rail's smallest width).
- Same rules as before: one self-contained file, no network, tokens of brief §10.2 only, no shadows, **no visible
  scrollbars** (`scrollbar-width: none` + `::-webkit-scrollbar { display: none }`, scrolling still works), invented
  placeholder text only (book "Designing Calm Software", "A Field Guide to Small Gardens", "Quarterly Notes"; user
  `sam`). Copy the **built** components' copy where they differ from the old mockup (e.g. the toast says "Moving…").

### 5.2 S1 screens and states

Screens: the UX1-A first-run screen (state `choose`), and the UX2-C settings dialog over a reader (state `normal`,
Full in use, Smaller not downloaded).

Option A, the menu button:
- Text button style (brief §10.4) + the app's Chevron icon pointing down, 16px, `margin-left: .25rem`;
  `aria-haspopup="menu"`, `aria-expanded`. Label "Import…" (UX1) / "Import a model…" (UX2).
- Menu: `bg`, 1px `line`, radius 10px, padding `.35rem`, `min-width: 15rem`, `z-index` above the dialog body; opens
  under the button, left edges aligned, gap `.25rem` (above the button if there's no room below). Items: `role="menuitem"`,
  height `2.25rem`, padding `.4rem .65rem`, radius 6px, `.875rem` `fg`, hover/focus `bg2`. Items: "Model file (.tar.bz2)…",
  "Unpacked model folder…". Keyboard: Enter/Space/↓ opens and focuses the first item, ↑/↓ move, Escape closes and
  returns focus to the button, Tab closes. Click outside closes.
- States: `choose`, `menu-open`, `settings`, `settings-menu-open`, then the shared ones below.

Option B, the quiet link:
- UX1: under the centred action row, a centred `<p>` `.8125rem` `fg2`: "Already unpacked it? " + text button
  "Import a folder…" at the same size (padding `0`, so it sits in the line).
- UX2: the row of two text buttons "Import a model from file…" · "Import a model folder…" (gap `.5rem`, wraps at 900).
- States: `choose`, `settings`, then the shared ones.

Shared states (both options; copy from §2): `folder-checking`, `folder-copying`, `folder-wrong`, `folder-unreadable`,
`busy` (UX1 downloading at 41 % with the import control disabled and its title; for A the menu button is disabled).
Show the folder states in the UX1 column (no heading, as the file states) and add a state `settings-folder-wrong`
(the line under the cards in the UX2 tab, as the built `UnmatchedImport`).

Faked interaction: "Unpacked model folder…" / "Import a folder…" opens the fake system dialog (brief §13) titled
"Select folder" with entries `kokoro-int8-multi-lang-v1_0` and `Holiday photos` (folder icons) and buttons
"Select" + "Cancel". Entry 1 → 1.5 s "Checking the folder…" → 2 s "Copying the voice files…" → the ready state.
Entry 2 → `folder-wrong`. "Model file (.tar.bz2)…" runs the existing file import.

### 5.3 S2 screens and states

Screen: the library at 1280 with the toast bottom-left (as `toast-ready`), and one frame over a reader at 900 (toast
above the pill).
- States: `ready`, `moving`, `save-failed`, `save-no-space`, `saved`, `file-gone`, `saved-file-gone` (from the
  "Saved to Music" toast; same copy as `file-gone`), `reveal-failed`, `narrow-save-failed` (reader at 900).
- Option A: the err box inside the toast = the app's err box (`err-bg`/`err-fg`, warning icon) with padding
  `.5rem .75rem` and radius 8px, `.875rem`; it sits between the book line and the buttons. Title per §3 table A.
- Option B: title row = warning icon + title in `err-fg`, 600 (the existing "Export stopped" look); the line in `fg`
  `.875rem`; buttons per §3 table B.
- Toast width stays `22rem`; ✕ top-right on every error state; no state may grow the toast past 4 lines of body text
  at 1280 (check `save-no-space`).
- Simulate drawer, new buttons: "Save fails", "Save: no space", "Delete the file", "File manager fails". In the fake
  save dialog, "Save" then lands in the chosen error instead of "Saved". "Save as…" from an error → "Moving…" → saved.
  "Open book" → the reader with the popover open on the export section.

### 5.4 S3 screens and states

Screen: a reader at 1280 (and 1200) with the **chapters rail open**: copy the rail from
`../lectrice/frontend/src/components/ChaptersPanel/ChaptersRail.module.css` and `ChaptersPanel.module.css` (fixed left,
`17rem`, header with the book title + close, filter row, a tree of ~14 invented chapter rows about gardens, enough to
scroll), the reading column with `padding-left: var(--rail-width)` (the web's `.besideRail`), the pill centred on the
window, and the toast.
- States: `rail-ready`, `rail-stopped`, `rail-saved`, `rail-closed` (rail closed, toast back bottom-left, the
  reference), and for B also `rail-scrolled` (the rail scrolled to the end: the last row sits fully above the toast).
- Option A: toast `left: 50%; transform: translateX(-50%); bottom: 5rem` while the rail is open.
- Option B: toast `left: .75rem; bottom: .75rem; width: calc(var(--rail-width) - 1.5rem)`, above the rail
  (`z-index` 20 > the rail's 5); the rail body's bottom padding = the toast's measured height + `1.5rem` while a toast
  shows. The buttons may wrap to two rows; nothing may be cut off.
- The rail's close button and the "Chapters" handle work in the mockup, and the toast moves at once when toggled.
- Check at 1200 and 1280: the toast doesn't overlap the rail, the pill or the rail handle; the 900 frame has no rail.

### 5.5 Screenshots

Headless Chrome at the window size with `shot=1`, as brief §15. Save to
`design/screens/desktop-small-s<n>-<opt>-<state>-<theme>[-900|-1200][-win].png`
(Linux and 1280 unless marked):

- S1: `a-choose-light`, `a-menu-open-light`, `a-settings-menu-open-dark`, `b-choose-light`, `b-settings-light`,
  `a-folder-copying-light`, `a-folder-wrong-light`, `a-busy-dark`, `a-menu-open-light-win`.
- S2: `a-save-failed-light`, `a-save-no-space-light`, `a-file-gone-dark`, `b-save-failed-light`,
  `b-save-no-space-light`, `b-file-gone-dark`, `b-saved-file-gone-light`, `b-reveal-failed-light`,
  `b-narrow-save-failed-dark-900`, `b-save-failed-light-win`.
- S3: `a-rail-ready-light`, `a-rail-ready-dark-1200`, `a-rail-stopped-light`, `b-rail-ready-light`,
  `b-rail-ready-dark-1200`, `b-rail-scrolled-light`, `a-rail-closed-light`.

When done: write `docs/progress/D5f.md` with the screenshot paths, the `xdg-open` command
(`xdg-open design/2026-10-24-desktop-ux-options.html#ux=s1&opt=a`), a ticked
copy of the checklist below, and anything where this brief was silent and what you did.

### 5.6 Checklist

- [ ] S1–S3 tabs added; UX1–UX4 unchanged (their deep links and screenshots still match).
- [ ] Every option shows all its states; the recommended one is marked; deep links restore exactly.
- [ ] Copy matches §2–§4 word for word.
- [ ] Menu: real `role="menu"` keyboard behaviour; the disabled state shows its title.
- [ ] Light and dark, Linux and Windows title bars, 1280 / 1200 / 900 where listed; no clipping, no horizontal scroll.
- [ ] No visible scrollbars, and the rail and dialogs still scroll (wheel + keyboard).
- [ ] Only the existing tokens; no shadows; reduced motion: no slide-in, no sliding bar.
