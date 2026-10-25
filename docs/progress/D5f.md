# D5f · S1–S3 added to the desktop UX options file (Fable, 2026-10-25)

Built from `docs/2026-10-25-desktop-ux-small-brief.md` §5 into the existing file (D5b). No UX decisions of my own; where
the brief was silent I copied the built components or took the most literal reading (listed at the end).

Open it: `xdg-open design/2026-10-24-desktop-ux-options.html#ux=s1&opt=a`

## What changed in the file

- Item tabs: UX1–UX4, a thin gap, then **S1 · S2 · S3** (tab `title` = the gap's name). Option tabs A · B; "Recommended"
  on S1-A, S2-B, S3-A. Hash `ux=s1|s2|s3` (e.g. `#ux=s2&opt=b&state=save-failed&size=1280&theme=light&os=linux&fit=0&shot=1`);
  `opt=c` on an S item falls back to A. A `<details>` note per option with the brief's description and Why/Against.
- Size control: **1200×800** added (`size=1200`).
- **S1 · Import a folder.** A: the import text button is a menu button (`aria-haspopup="menu"`, `aria-expanded`, the
  app's Chevron rotated to point down, 16px, `.25rem` gap) opening a `role="menu"` with "Model file (.tar.bz2)…" and
  "Unpacked model folder…" (bg, 1px line, radius 10px, padding .35rem, min-width 15rem, items 2.25rem / .4rem .65rem /
  radius 6px / .875rem, hover + focus bg2). Keyboard: Enter/Space/↓ open and focus the first item, ↑/↓ move (wrapping),
  Home/End, Escape closes and returns focus to the button, Tab closes and moves on, click outside closes. "Import…" on the
  first-run column (also in the "damaged twice" state), "Import a model…" under the settings cards. B: "Import from file…"
  · "Not now, just read" plus the centred `.8125rem` fg2 line "Already unpacked it? Import a folder…" (padding 0); in
  settings "Import a model from file…" · "Import a model folder…". Shared states with the brief's copy:
  `folder-checking`, `folder-copying`, `folder-wrong` (+ "Pick another folder…", "Where do I get it?"),
  `folder-unreadable`, `busy` (import control disabled with the title "Wait for the download to finish, or cancel it."),
  `settings-folder-wrong` (the built `UnmatchedImport` line under the cards). Faked "Select folder" dialog with the two
  folder entries and Select/Cancel: entry 1 → 1.5 s "Checking the folder…" → 2 s "Copying the voice files…" → ready;
  entry 2 → `folder-wrong`. The file entry runs the existing file import.
- **S2 · Toast errors.** The library at 1280 with the toast bottom-left (as `toast-ready`), and `narrow-save-failed` over
  a reader (900: centred above the pill). States `ready`, `moving` (built copy "Moving…" + small bar), `save-failed`,
  `save-no-space`, `saved`, `file-gone`, `saved-file-gone`, `reveal-failed`, `narrow-save-failed`, and `open-book`
  (extra: the reader after "Open book", popover open on the export section showing its own error). A: err box inside the
  toast (`err-bg`/`err-fg`, warning icon, padding .5rem .75rem, radius 8px, .875rem) between the book line and the
  buttons, titles per §3 table A. B: warning icon + err-fg 600 title, one `fg` line, buttons per §3 table B. ✕ on every
  error state; width stays 22rem; the error text sits inside the toast's `role="status"` (no nested alert). Simulate:
  "Save fails", "Save: no space", "Delete the file", "File manager fails" arm the next Save / Show in folder; "Save as…"
  from an error → fake Save dialog → "Moving…" → "Saved to Music".
- **S3 · Toast vs rail.** A reader with the chapters rail copied from `ChaptersRail.module.css` /
  `ChaptersPanel.module.css` (fixed left, 17rem, header = book title + close, filter row with "Filter titles" +
  Expand all / Collapse all, a tree of 14 invented chapters in 3 parts with 3 sections under the current chapter 3, length
  + progress bars, page numbers, check marks, "38%" on the current chapter; scrolls), the reading column with
  `padding-left: var(--rail-width)`, the pill centred on the window, the toast. States `rail-ready`, `rail-stopped`,
  `rail-saved`, `rail-closed` (handle top-left, toast bottom-left), and for B `rail-scrolled`. A: toast `left: 50%;
  translateX(-50%); bottom: 5rem` while the rail is open. B: `left: .75rem; bottom: .75rem; width: calc(var(--rail-width)
  - 1.5rem)`, z-index 20 over the rail; the rail body's bottom padding = the toast's measured height + 1.5rem while a
  toast shows (buttons wrap to two rows). The rail's ✕, the "Chapters" handle and the pill's Chapters button toggle it;
  the toast moves at once (no slide-in on a re-render). Under 1200 px the rail is hidden (the 900 frame has no rail) and
  the toast falls back to the narrow placement.
- UX1–UX4: untouched. Their code paths produce the same markup; the 43 `desktop-ux*.png` deep links were re-shot with
  the D5b command and are **byte-identical** to the committed files.

## Screenshots (26, `design/screens/desktop-small-*.png`, 1280×800 / 1200×800 / 900×700, Linux unless `-win`)

S1: `s1-a-choose-light`, `s1-a-menu-open-light`, `s1-a-settings-menu-open-dark`, `s1-b-choose-light`,
`s1-b-settings-light`, `s1-a-folder-copying-light`, `s1-a-folder-wrong-light`, `s1-a-busy-dark`,
`s1-a-menu-open-light-win`.
S2: `s2-a-save-failed-light`, `s2-a-save-no-space-light`, `s2-a-file-gone-dark`, `s2-b-save-failed-light`,
`s2-b-save-no-space-light`, `s2-b-file-gone-dark`, `s2-b-saved-file-gone-light`, `s2-b-reveal-failed-light`,
`s2-b-narrow-save-failed-dark-900`, `s2-b-save-failed-light-win`.
S3: `s3-a-rail-ready-light`, `s3-a-rail-ready-dark-1200`, `s3-a-rail-stopped-light`, `s3-b-rail-ready-light`,
`s3-b-rail-ready-dark-1200`, `s3-b-rail-scrolled-light`, `s3-a-rail-closed-light`.

Made with headless Chrome 154 (network blocked with `--host-resolver-rules="MAP * ~NOTFOUND"`, `--hide-scrollbars`,
window = the frame size, `fit=0&shot=1`), captured over the DevTools protocol 400 ms after load: the D5b
`--screenshot --virtual-time-budget` command caught the toast mid slide-in (semi-transparent) on about half the frames.

## Checklist (§5.6)

- [x] S1–S3 tabs added; UX1–UX4 unchanged (their deep links and screenshots still match: 43 of 43 byte-identical).
- [x] Every option shows all its states; the recommended one is marked; deep links restore exactly (headless check of
      all 564 S-item option/state/size/theme/system combinations: hash and view restored, no horizontal overflow, toast
      inside the window and clear of the pill, the rail and the rail handle, menu and dialogs inside the window).
- [x] Copy matches §2–§4 word for word (the smoke test asserts the folder, save, no-space, file-gone and reveal texts
      and the toast titles for both options).
- [x] Menu: real `role="menu"` keyboard behaviour (Enter/Space/↓ open + focus the first item, ↑/↓, Home/End, Escape →
      button, Tab closes and moves on, click outside); the disabled state shows its title (`busy`, both options).
- [x] Light and dark, Linux and Windows title bars, 1280 / 1200 / 900 where listed; no clipping, no horizontal scroll.
- [x] No visible scrollbars (`scrollbar-width: none` + `::-webkit-scrollbar { display: none }`); the rail and the
      dialogs still scroll (wheel and PageDown verified headlessly).
- [x] Only the existing tokens (plus `--rail-width: 17rem` from the web's tokens); no shadows (0 elements with a
      box-shadow); reduced motion: no slide-in, no sliding bar (checked with emulated `prefers-reduced-motion`).
- [x] Zero console errors or warnings and no network request other than the file itself, in the smoke test of the
      faked interactions (menu keys, folder import right/wrong/unreadable, settings folder import to "Installed",
      S2 save/fail/no-space/file-gone/reveal-failed/open-book for A and B, rail close/handle/pill/filter/expand/scroll,
      stopped → Open book).

## Where the brief was silent, and what I did (literal readings; Opus may want to change these)

- **`busy` (UX1 downloading at 41 %)**: the built downloading column has no import control, so the disabled control is
  placed in the column's centred text row: "Cancel · Import… ▾ · Meanwhile, open a PDF" (A) or "Cancel · Import from
  file… · Meanwhile, open a PDF" + the quiet line, all disabled with the title (B).
- **After a good folder** on the first-run screen the mock passes through the existing "Starting the voice…" (1.5 s)
  before "The voice is ready", as the file import does; in the settings dialog the imported Smaller model ends as
  "Installed · 173 MB on disk" + "Use this" (the existing mock logic), not "In use".
- **The menu escapes the dialog**: it is `position: fixed` and placed by measurement under the button (left edges
  aligned, 4px gap), above it only when the window has no room below; otherwise the dialog's `overflow: hidden` would
  clip it. z-index 40 (over the dialog).
- **The menu's first item is focused on a mouse open too** (the brief specifies keyboard opens only); ↓ on the last
  item wraps to the first.
- **S1-B "damaged twice"** keeps the plain "Import from file…" (the brief names only A there).
- **Rail header**: book title + close only, as written (the built rail also has a "current chapter" locate button).
- **The pill's Chapters button** also toggles the rail in S3 (`aria-expanded` follows it); the brief lists the ✕ and
  the handle.
- **S2-A "File not found"** has no book line (the table's body column lists only the err box); **"reveal-failed"** shows a
  plain "Show in folder" only (no "Save as…"), as both tables list.
- **Simulate buttons arm the next action** (Save → the chosen error; Show in folder → file gone / didn't open) and clear
  after firing once, as "Save as… again → Moving… → Saved" asks; they change nothing on screen by themselves.
- **Extra state** `open-book` (marked "(extra)") so the reader after "Open book" has a label in the State select; in
  the narrow S2 frame the label stays `narrow-save-failed` while the toast goes through Moving → Saved.
- **Rail under 1200 px**: hidden with a container query on the app width (≤ 1150 px) and the reading column loses its
  rail padding; `rail-*` states at 900 therefore show a plain reader with the toast above the pill.
- **Rail content** is invented: "Designing Calm Software" with 14 garden-named chapters in three parts; chapter 3 is the
  one in the reading view (3.1 read, 3.2 current, 3.3 unread); the filter and Expand all / Collapse all work (filtering
  keeps the tree, all rows open).
- **Toast re-renders**: the mock rebuilds the DOM on every action, which would replay the toast's slide-in; in S2/S3 a
  toast already on screen gets `animation: none` on a re-render so toggling the rail moves it at once. UX3-C keeps its
  D5b behaviour.
- **S1's UX1-only flows** ("Not now, just read", "Go to library", "Open a PDF…") do nothing in the S1 tab (it has no
  library states); the Simulate buttons of UX1 are available in S1 (the "damaged twice" state shows the menu).
- **The err box inside the toast** carries no `role="alert"` (the toast is already `role="status"`), unlike the panel's
  box.

Not done on purpose: no git, nothing outside `design/` and this note; the scratch harness (CDP smoke test, state
matrix, screenshot and regression scripts) lives only in the session scratchpad.
