# D5b · Desktop UX options file (Fable, 2026-10-24)

Built from `docs/2026-10-24-desktop-ux-brief.md` §8–§15. No UX decisions of my own; where the brief was silent I copied
the web app or took the most literal reading (listed below).

Open it: `xdg-open design/2026-10-24-desktop-ux-options.html`

## What is in the file

One self-contained local HTML file (no external assets, no network, system fonts). Prototype chrome on top (item tabs
UX1–UX4, option tabs A/B/C with a "Recommended" tag, State select, Size, Theme, System, Fit to screen, a `<details>`
note per option with the brief's description and "why", and a Simulate drawer for UX1–UX3). Below it a fake native
window (GNOME or Windows 11 title bar, 1280×800 or 900×700 CSS px including the title bar, scaled down to fit, never up).

- **UX1** A "One calm screen", B "Three-step wizard", C "Library first": all 23 states of §12 (+ `welcome` for B).
- **UX2** A "Settings page", B "In the pill popover" (+ `library-panel`), C "Settings dialog": all 9 states.
- **UX3** A "Popover section", B "Export dialog" (+ `popover-row`), C "Popover section + ready toast" (+ the 4 toast
  states): all 16 states; ffmpeg states only on Linux, `export-broken` only on Windows (the State select is filtered).
- **UX4** A "About tab", B "Classic About box" (+ `licenses-modal`), C "About page": all states.
- Deep links: `#ux=…&opt=…&state=…&size=…&theme=…&os=…&fit=…&shot=…`; every control writes the hash, loading a hash
  restores the view; `shot=1` hides the chrome and puts the window at 100 % in the top-left corner.
- Faked interactions per §13: download clock (3 s "Starting…", 25 MB/s shown as 2.1 MB/s with a proportional time
  left, pause/resume/cancel, checking → unpacking → starting the voice → ready), the Simulate buttons, the sample
  (1 s spinner, 4 s playing), the mock system file dialogs for Import and Save as (labelled "System file dialog —
  mock", in the chosen system's style), the export clock (~15 s), cancel-confirm, Save as → moving → saved, Show in
  folder note, ffmpeg boxes with Copy → Copied, the settings dialog (gear / "Settings…" / Ctrl+, / Escape / ✕),
  switch-confirm → "Switching…" → swap, delete-confirm, About's Copy details / Show text / link notes.
- Keyboard: everything is a real button/link/radio/select; focus goes to the main action after each faked step;
  one polite live region for download/export progress, updated at most once a second.

## Screenshots (43, `design/screens/`)

Made with `google-chrome --headless=new --disable-gpu --host-resolver-rules="MAP * ~NOTFOUND" --window-size=W,H
--virtual-time-budget=3000 --hide-scrollbars --screenshot=… '<file>#…&fit=0&shot=1'`; all exactly 1280×800 or 900×700.

UX1: `desktop-ux1-a-choose-light.png`, `-a-selected-light`, `-a-downloading-light`, `-a-downloading-dark`,
`-a-paused-light`, `-a-offline-light`, `-a-failed-checksum-light`, `-a-no-space-dark`, `-a-ready-light`,
`-a-ready-dark-900`, `-a-import-wrong-light`, `-a-library-downloading-light`, `-a-reader-no-voice-dark`,
`-b-welcome-light`, `-b-selected-light-900`, `-c-choose-light`, `-c-library-downloading-dark`, `-a-choose-light-win`.
UX2: `desktop-ux2-a-normal-light.png`, `-b-normal-dark`, `-c-normal-light`, `-c-both-installed-dark`,
`-c-downloading-light-900`, `-c-confirm-switch-light`, `-c-confirm-delete-dark`.
UX3: `desktop-ux3-a-idle-light.png`, `-a-running-dark`, `-a-done-light`, `-a-saved-light`, `-a-saved-light-win`,
`-a-ffmpeg-missing-light`, `-a-ffmpeg-missing-dark-900`, `-a-disk-full-light`, `-b-done-light`, `-c-toast-ready-light`,
`-c-toast-narrow-dark-900`, `-a-export-broken-light-win`.
UX4: `desktop-ux4-a-about-light.png`, `-a-license-open-dark`, `-a-about-light-win`, `-b-about-light`,
`-b-licenses-modal-dark`, `-c-about-light-900`.

## Checklist (§14)

- [x] One file, opens offline, no network requests (headless run with the resolver blocked: zero requests other than
      the file itself), no published Artifact, no book text (reader text is four invented paragraphs about gardens
      and software; book titles are the brief's placeholders).
- [x] Every item has A, B, C; each option shows all its §12 states; the recommended one is tagged.
- [x] 1280×800 and 900×700 for every state: a headless check of all 337 item/option/system/state combinations × 2
      sizes × 2 themes found no horizontal overflow, no dialog/popover/toast outside the window and no toast over
      the pill (at 900 the toast sits centred above the pill).
- [x] Light and dark from the tokens; the title bar follows; System follows the OS (checked with emulated
      `prefers-color-scheme: dark`; Light/Dark override it).
- [x] Windows and Linux: title bar, saved path, "Linux x64"/"Windows x64", FFmpeg credit + license row only on
      Windows, ffmpeg states only on Linux, "part of Lectrice is missing" only on Windows.
- [x] No visible scrollbar anywhere (`scrollbar-width: none` + `::-webkit-scrollbar { display: none }` on every
      element); wheel and PageDown scrolling of the reader verified headlessly; the license text is its own
      scroll area.
- [x] Copy from §3–§6 word for word, numbers 350/384/132/173/934/505 MB (and 610 MB free in the disk-full state).
- [x] Radio cards wrap real `<input type="radio">`; dialogs are `<dialog>` elements closed by Escape and ✕;
      progress bars have `aria-valuetext`; buttons say what they do ("Download 350 MB", "Export whole book (M4B)").
- [x] Deep links restore exactly (checked for all 337 combinations); `shot=1` shows only the window at 0,0.
- [x] Reduced motion: no slide-in, no spinning, indeterminate bars static at 30 % (checked with emulated
      `prefers-reduced-motion: reduce`).
- [x] Only the §10.2 tokens; no shadows; the only extra colours are the title-bar imitation and the dialog backdrop
      from §10.1/§10.4 (kept as prototype-only variables next to the tokens).
- [x] Smoke test of the faked interactions (download, pause/resume/cancel, lose internet + countdown + try now,
      finish, sample, not now, meanwhile, details, import right/wrong file, no-space → Smaller instead, wizard
      next/back, C details and Hear it, settings open/close/Ctrl+,/Escape, card download, switch confirm, delete,
      popover sub-view, gear panel, export start → running → cancel-confirm → done → toast → save as → moving →
      saved → file gone → export again, ffmpeg missing + Copy, export dialog, toast Open book / dismiss, About copy,
      show/hide text, links, licenses modal, Escape closing only the top modal): all pass, **no console errors or
      warnings**.

## Where the brief was silent, and what I did

- **Modal dialogs inside the fake window.** `showModal()` puts a dialog in the browser's top layer, which ignores
  the scaled window frame (the dialog would float over the whole page, outside the window). The dialogs are therefore
  real `<dialog>` elements rendered open inside the window, with their own backdrop, Escape handled by the page, and
  the screen behind them made `inert` (so Tab stays inside the dialog, like a native modal). The real app can use
  `showModal()` as the brief says.
- **The clock is frozen when `shot=1`**, so a screenshot shows the exact numbers of the state (142 MB · 41 %,
  2,914 of 6,940 sentences) instead of whatever the fake download had reached when Chrome captured it.
- **Extra states in the State select** (marked "(extra)"): UX1 `library` (plain library after "Go to library"),
  `library-ready` (the library with the strip "The voice is ready. ▶ Hear it", which is where "Meanwhile, open a
  PDF" ends up when the download finishes) and `reader-downloading` (the §3 "Elsewhere" row "Getting the voice ·
  41 %"); UX2 `library` (the library with the header gear, where "← Library" goes).
- **UX1-C "Not now, just read"**: §11 lists only Download + "Import from file…" in the card, but the states table
  says the Choosing buttons are the same in all options, so the card has the text button too.
- **Import button during a download**: the UX1 download states show no Import button, so the disabled variant with
  the title "Wait for the download to finish, or cancel it." appears where Import is visible during a download: the
  settings card list (UX2) and the UX1 failure state's "Import from file…".
- **Time left formula** is used everywhere (remaining MB ÷ 2.1 MB/s; under 60 s → "under a minute left"), so the
  UX2 one-line example "41 MB of 132 MB · 31 %" reads "under a minute left" (91 MB at 2.1 MB/s is 43 s), not the
  brief's illustrative "about 1 min left".
- **UX2 one-line error copies** (the brief says "the UX1 lines, shortened to one line"): damaged twice → "The
  download was damaged twice, so Lectrice stopped."; HTTP → "The download failed. Try again in a moment."; no space
  → "Not enough space. Smaller needs 505 MB free on this drive; there's 300 MB free now."; offline → "No internet
  connection. Trying again in 30 s".
- **"Try again" after disk full** pretends the user freed space (the free-space variable goes back to 23.4 GB), so
  the flow can continue in the mock.
- **No-space in UX2** uses 300 MB free (so Smaller doesn't fit either); UX1 uses the brief's 610 MB.
- **UX1 import state heading**: the states table gives only the progress line, so the card shows just "Checking the
  file…"/"Unpacking…" with no heading.
- **Pill status** in all readers is "Ch. 3 · p. 41" (the brief's UX2-C text), except "No voice installed" /
  "Getting the voice · 41 %".
- **Header gear**: shown in UX2 and UX4 (all options) as the brief's §10.4 lists; UX1 and UX3 keep the plain
  library header. "Settings…" is in the popover everywhere except UX2-B, which has the "Model · Full quality ›" row.
- **UX2-A's About item** goes to the UX4-C About page and its "← Settings" comes back (the brief pairs them); the
  State select then shows UX4-C.
- **The "no voice" popover** replaces only the Voice row, as written; the export section is left as is.
- **Library placeholders**: 412 / 188 / 36 pages, "opened 2 hours ago / yesterday / 3 days ago" (invented).
- **UX4-B "About Lectrice" in the settings dialog**: the dialog has only the "Voice model" tab plus a text button
  "About Lectrice…" at the bottom of the content.
- **UX1 free-space line** shows "23.4 GB" from `freeMb = 23400` (§13), formatted as GB above 1000 MB.
- Chrome 154 applies `place-items` to block layout, so the `shot=1` stage sets `place-items: start` explicitly;
  otherwise the window was centred in a wider viewport.

Not done on purpose: no git, nothing outside `design/` and this note; the scratch test harness (CDP smoke test and
screenshot script) lives only in the session scratchpad.
