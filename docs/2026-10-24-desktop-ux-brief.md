# Lectrice Desktop: UX brief for UX1–UX4 (D5a, 2026-10-24)

Status: **options + recommendations for the user; build instructions for Fable.** Opus wrote this (research, options,
decisions, exact specs). **Fable builds §8–§13 and makes no design decisions of its own.** Where this brief is silent,
copy what the web app (`../lectrice/frontend/src`) already does and say so in the progress note.

Inputs: `docs/2026-10-24-desktop-spec.md` (§4.4 commands, §8 ffmpeg, §9 model download, §11 window, §16 design items),
`docs/2026-10-24-desktop-plan.md` (D5), the web frontend (tokens, controls, the pill + popover = option D, ExportPanel),
`../lectrice/design/2026-10-06-reader-options.html`, `../lectrice/design/2026-10-23-chapter-options-v2.html`,
Android logic files 01, 10, 11, 16, 18 and the approved Android mockup (for **flows and copy**, not looks).

Reading guide for the user: **§1 summary, §2–§6 options and my pick per item, §7 questions.** §8 onwards is for Fable.

Design words used here (explained once):
- **Modal dialog**: a box over the page that you must close before using the page behind it (like "Save as").
- **Popover**: a small panel that opens next to a button and closes when you click elsewhere (the pill's "⋯" panel).
- **Toast**: a small card that slides in at the edge of the window to tell you something happened, with one or two
  buttons; it doesn't block anything.
- **Radio card**: a big clickable card that works like a radio button (pick one of several).
- **Banner / strip**: a full-width line under the header that carries a status and one action.
- **Empty state**: what a screen shows when there's nothing in it yet.

---

## 1. Summary

| Item | Options | My pick | Why, in one line |
|---|---|---|---|
| UX1 First run: get the voice | A one calm setup screen · B three-step wizard · C library first, setup card on top | **A** | one screen, no Next/Back, still says everything; reading is never blocked ("Not now, just read") |
| UX2 Voice model settings | A settings page · B inside the pill popover · C settings dialog | **C** | opens over whatever you're doing, so playback and the book stay put; also holds About |
| UX3 Export, on desktop | A popover section only · B export dialog · C popover section + "ready" toast anywhere | **C** | an export takes ~2 h; when it's done you're usually somewhere else, and v1 has no OS notifications |
| UX4 About & licenses | A tab in the settings dialog · B classic small "About" box · C full About page | **A** | one place for app settings and app facts; follows UX2's choice |

Nothing visual is invented: every option is built from the web app's tokens, buttons, popover, drop-zone card and banner.
No new colour tokens.

## 2. Facts the designs rely on (verified)

| Fact | Value | Source |
|---|---|---|
| Models | **Full quality** `kokoro-en-v1_0-fp32`: 350 MB download, 384 MB on disk. **Smaller** `kokoro-en-v1_0-int8`: 132 MB download, 173 MB on disk | spec §9.1 |
| Space needed to install | download left + installed + 200 MB → Full **934 MB**, Smaller **505 MB** | spec §9.2 |
| English voices | 28, same in both models; default `af_heart` = "Heart · American English" | Android 16, main CLAUDE.md |
| Sample line (fixed) | "This is how I sound when I read your books aloud." (route `GET /api/voices/{id}/sample` exists) | Android 01 §3.7, `lectrice-api` |
| Download states | Choosing → Downloading ⇄ Paused → Verifying → Ready; plus WaitingForNetwork (retry 30 s → 5 min), Retrying (1st damaged), Failed (2nd damaged = `ModelChecksumMismatch`, HTTP = `ModelDownloadFailed`), NoSpace (`StorageFull`), EngineFailed | spec §9.2 |
| Import | a `.tar.bz2` whose SHA-256 matches the manifest: `kokoro-multi-lang-v1_0.tar.bz2` or `kokoro-int8-multi-lang-v1_0.tar.bz2` | spec §9.2 |
| Export | M4B only, whole book, background, resumes after restart. `export_save_as` **moves** the file (native dialog, default folder Music, name `{Title} - {Voice}.m4b`), `export_reveal` = Show in folder | spec §4.4, §8 |
| ffmpeg | Linux: system `ffmpeg`, needs the `aac` encoder + `ipod` muxer; missing → `ExporterUnavailable`. Commands: Fedora `sudo dnf install ffmpeg-free`, Debian/Ubuntu `sudo apt install ffmpeg`. Windows: bundled | spec §8.1 |
| Model switch vs exports | an export is tied to the model it started with; while the other model is loaded it **waits** (`waitingForEngine`) | core `exports/jobs.rs` |
| Window | native title bar, no menu bar; first start 1200×860, min 720×540 | spec §11 |
| Version line | "Version 0.1.0 · core and UI 0.3.0" (`app_info()`) | spec §4.4, plan W5 |

Placeholder book titles (invented, safe for the public repo; the same ones the Android mockup uses): "Designing Calm
Software", "A Field Guide to Small Gardens", "Quarterly Notes". **Never text from the user's books.** Placeholder user
name in paths: `sam` / `Sam`.

## 3. UX1 · First run: choose and download the voice

Shown when `model_status()` says no model is installed and the user hasn't chosen "Not now, just read" before.

### Option A · "One calm screen" (recommended)

The library header stays (brand + tagline). Below it, one centred column (`34rem` wide, like the drop-zone card but solid
border) holds everything; the same card changes in place through the states:

1. Heading + two-sentence intro.
2. Two **radio cards side by side** (stacked below 760 px of content width), nothing pre-selected.
3. Hint "Not sure? Pick Full quality." + free space line.
4. Primary button (disabled "Choose a model" → "Download 350 MB"), then text buttons "Import from file…" and
   "Not now, just read".
5. After Download: the cards collapse into one line ("Full quality · 350 MB"), the progress block appears, with Pause /
   Cancel and "Meanwhile, open a PDF".
6. Ready: a **sample card** (big round play button + "Heart · American English" + the sample line in the reading serif),
   then "Open a PDF…" (primary) and "Go to library".

Why: a desktop window has room for the whole decision on one screen; no Next/Back to learn; the user sees size, choice
and action together. Same flow as Android S1–S4, minus the welcome step (the intro sentence does that job).

### Option B · "Three-step wizard"

Like a Windows installer: a centred panel (`36rem`) with a step line "1 Welcome · 2 Choose · 3 Get the voice" at the top
and a footer bar with "Back" (left) and the primary action (right). Step 1: what Lectrice does (three short points) +
"Not now, just read". Step 2: the two radio cards **stacked as rows** + "Import from file…". Step 3: progress, then
the sample and "Open a PDF…".

Why you might like it: very familiar on Windows; each step has one job. Against: three screens and a Back button for one
real decision.

### Option C · "Library first"

No setup screen. The normal library opens (drop zone + recent list); **above the drop zone** a setup card (same width as
the recent list, `40rem`) says "Lectrice needs a voice to read aloud" with two **compact radio rows** (name · size · one
line) and "Download". After Download the card shrinks to a **slim strip** under the header ("Downloading the voice · 41 %"
+ bar + Pause + Details). Ready → the strip turns into "The voice is ready. ▶ Hear it" with a close ✕.

Why you might like it: nothing in the way; you can open a PDF from second one. Against: the most important choice of the
first run sits next to everything else and is easy to skip or misread.

### States (all options; copy is the same; ⟨…⟩ = real numbers)

| State | Copy | Buttons |
|---|---|---|
| Choosing | h1 "Choose a voice to get started" · p "Lectrice reads with a natural voice that runs on this computer. It's a one-time download. After that everything works offline, and your books never leave this computer." | primary disabled **"Choose a model"** · text "Import from file…" · text "Not now, just read" |
| Card: Full quality | name "Full quality" · "350 MB download · 384 MB on disk" · "Sounds the most natural." | radio |
| Card: Smaller | name "Smaller" · "132 MB download · 173 MB on disk" · "Saves space. A little less natural." | radio |
| Under the cards | "Not sure? Pick Full quality." · "Both have the same 28 English voices. You can switch later in Settings." · muted "Free space on this drive: 23.4 GB" | — |
| Selected | card gets the selected look (§10.4) | primary **"Download 350 MB"** / **"Download 132 MB"** |
| Starting (first 3 s) | "Downloading the voice" · "Starting…" (bar indeterminate) | Pause · Cancel |
| Downloading | "Downloading the voice" · "142 MB of 350 MB · 41 %" · "2.1 MB/s · about 2 min left" (under 60 s: "under a minute left") · help "You can open a PDF meanwhile. The download keeps going." | secondary "Pause" · text "Cancel" · text "Meanwhile, open a PDF" |
| Paused | "Paused · 142 MB of 350 MB" | primary "Resume" · text "Cancel" |
| No internet (WaitingForNetwork) | "No internet connection. The download continues by itself when you're back online." · muted "Trying again in 30 s" (counts down; later 1 min, 2 min, 5 min) | secondary "Try now" · text "Cancel" |
| Retrying (1st damaged part) | "Part of the download was damaged. Downloading it again…" (bar continues) | Pause · Cancel |
| Failed checksum (2nd) | err box "The download was damaged twice, so Lectrice stopped. Check your connection and try again." | primary "Try again" · text "Import from file…" |
| Failed (HTTP) | err box "The download failed. Try again in a moment." | primary "Try again" |
| Disk full / no space | err box "Not enough space. Full quality needs 934 MB free on this drive while it installs (350 MB download, 384 MB installed, 200 MB to spare). There's 610 MB free now. Free up space, then try again." + if the other model fits: plain line "Smaller needs 505 MB and fits." | primary "Try again" · secondary "Download Smaller instead" (only if it fits) |
| Verifying | "Checking the download…" then "Unpacking…" (indeterminate bar) | none (takes seconds) |
| Engine loading | "Starting the voice…" (spinner in the sample's play button) | — |
| Engine failed | err box "The voice couldn't start. Try again, or download it again." | primary "Try again" · text "Download again" |
| Ready | h1 "The voice is ready" · sample card: play button · "Heart · American English" · serif italic "This is how I sound when I read your books aloud." | primary "Open a PDF…" · secondary "Go to library" |
| Sample playing | play button shows pause icon, `aria-label="Stop sample"` | — |
| Import: checking | "Checking the file…" (indeterminate) then "Unpacking…" | — |
| Import: wrong file | err box "This file isn't a Lectrice voice model. Pick kokoro-multi-lang-v1_0.tar.bz2 or kokoro-int8-multi-lang-v1_0.tar.bz2." | primary "Pick another file…" · text link "Where do I get it?" (opens the sherpa-onnx release page in the browser) |
| Import: unreadable | err box "This file couldn't be opened." | "Pick another file…" |
| Import during a download | "Import from file…" disabled, title "Wait for the download to finish, or cancel it." | — |

**Elsewhere while the model is missing or downloading** (same in all options; option C uses the strip as its main UI):

| Where | State | Copy |
|---|---|---|
| Library strip (under header, `bg2`, 1px bottom `line`) | no voice ("Not now" chosen) | "No voice yet: Lectrice can show your PDFs but can't read them aloud." · secondary "Get the voice" |
| | downloading | "Downloading the voice · 41 %" + 4 px bar (120 px) · text "Details" |
| | paused | "Voice download paused · 41 %" · secondary "Resume" · text "Details" |
| | failed / no space | err strip (StatusBanner look) "The voice download stopped." · "Details" |
| Reader pill | no voice | play disabled; status "No voice installed" |
| | downloading | play disabled; status "Getting the voice · 41 %" |
| Reader popover | no voice | the Voice row is replaced by "No voice yet." + secondary "Get the voice…" |

Windows/Linux notes: "Import from file…" opens the **native** file dialog (filter "Voice model (*.tar.bz2)"). SmartScreen
("Windows protected your PC → More info → Run anyway") happens **before** the app starts, so no in-app screen can help;
it belongs in the README and release notes, not in UX1.

## 4. UX2 · Voice model settings

### Option A · "Settings page"

A gear button "Settings" at the right of the library header opens a full page (`#/settings`): the library header with a
"← Library" link, a left list ("Voice model", "About") at 1280 wide, tabs on top at 900 wide, content `40rem`. Leaving
the reader for it stops playback (the reader page unmounts), which is the main reason it's not my pick.

### Option B · "In the pill popover"

The popover gets a row "Model · Full quality ›". Clicking swaps the popover's content to a "Voice model" sub-view
(← back header) inside the same `21rem` panel. From the library, the header gear opens the same panel as a popover under
the gear. Tight: two model cards with progress fit, but there's no room for About.

### Option C · "Settings dialog" (recommended)

A modal dialog (`44rem` × up to `34rem`, centred) with a left list "Voice model" / "About" and the content on the right
(at 900 wide the list becomes two tabs on top). Opens from: the library header's gear "Settings", a new "Settings…"
button in the pill popover (next to "Open another PDF…"), and **Ctrl+,** (the usual desktop shortcut for preferences).
Escape or ✕ closes it. The book keeps playing behind it.

### Content (all options)

Two **model cards** stacked, same names and sizes as UX1, each with a status line and buttons:

| Card state | Status line | Buttons |
|---|---|---|
| In use | ✓ (accent) "In use · 384 MB on disk" | none |
| Installed, not in use | "Installed · 173 MB on disk" | secondary "Use this" · text (err-fg) "Delete…" |
| Not downloaded | "Not downloaded · 132 MB download" | secondary "Download 132 MB" |
| Downloading / paused / no internet / failed / no space | the UX1 lines, shortened to one line + 4 px bar ("41 MB of 132 MB · 31 % · about 1 min left") | Pause/Resume · Cancel · Try again |
| Switching | "Switching… The voice restarts in a few seconds." (spinner) | — |

Below the cards: text button "Import a model from file…" and muted "Both models have the same 28 English voices."

Dialogs (in-app, small modal, `26rem`; buttons right-aligned, primary last, matching the app):
- **Switch while an export uses the current model:** title "Switch to Smaller?" · "“Designing Calm Software” is being
  exported with Full quality. It will wait until Full quality is in use again." · "Cancel" · primary "Switch".
  (No dialog when no unfinished export uses the current model.)
- **Delete:** title "Delete the Smaller model?" · "Frees 173 MB. You can download it again later." · "Cancel" ·
  primary (err look) "Delete".
- **Delete refused:** title "An export uses this model" · "Cancel that export first, or wait until it's done." · "OK".
- The model in use can't be deleted (no button).

## 5. UX3 · Export, on desktop

### Option A · "Popover section" (minimal)

Today's "Export audio" section of the pill popover, renamed **"Export audiobook"**, the Format menu removed (M4B only),
the "Download" link replaced by **Save as…** and **Show in folder**. Everything happens in the `21rem` popover.

### Option B · "Export dialog"

The popover shows one row "Export audiobook…" (with "Exporting · 42 %" or "Ready" on its right when relevant). Clicking
opens a modal dialog (`32rem`) with the whole export: what you'll get, progress, done actions, the ffmpeg help with room
to breathe. Closing it while it runs is fine; the row keeps the status.

### Option C · "Popover section + ready toast" (recommended)

Option A's section, **plus a toast** that appears on **any screen** (library or any book) when an export finishes or stops:
"Audiobook ready" · title · "Save as…" · "Show in folder" · ✕. Position: bottom-left, `22rem`, `1rem` from the edges;
when the window content is narrower than 1100 px it sits centred **above the pill** (bottom `5rem`) so they don't overlap.
It stays until dismissed or acted on; one toast per export.
Why: an 8-hour book takes ~2 h to export; when it finishes the user is listening to another book or in the library, and v1
has no OS notifications. **Needs** a way to see exports of all books (today only per book): Opus adds it in D6
(e.g. a list of unfinished/just-finished exports); if that's not wanted, C falls back to A.

### States (same copy in all options)

| State | Copy | Buttons |
|---|---|---|
| Idle | title "Export audiobook" · "One M4B file with chapter marks. Plays in any audiobook app." · muted "Heart voice · Full quality · code and tables: cue only · about 8 h of audio" | secondary **"Export whole book (M4B)"** |
| Starting | — | disabled "Starting export…" |
| Queued | "Waiting to start…" (indeterminate bar) | text "Cancel export" |
| Waiting for the other model | "Waiting: this export uses the Full quality model. It continues when Full quality is in use again (Settings → Voice model)." | text "Cancel export" |
| Running | "Exporting · 42 %" + bar · "2,914 of 6,940 sentences · about 1 h 5 min left" · muted "Listening comes first: the export slows down while you listen." · reassurance (plain `fg`, not muted) "You can keep reading or close this. If you quit Lectrice, the export continues the next time you open it." | text "Cancel export" |
| Cancel confirm (small modal) | title "Cancel this export?" · "The parts made so far are deleted." | "Keep exporting" · primary (err look) "Cancel export" |
| Paused: disk full | err box "The export stopped: the disk is full. The finished parts are kept. Free up space, then continue." | primary "Continue" · text "Cancel export" |
| Failed | err box "The export stopped and can't continue. Start it again." | primary "Start again" |
| Done | ✓ "Audiobook ready" · "8 h 10 min · 231 MB · M4B · Heart" | primary **"Save as…"** · secondary "Show in folder" · text "Export again" |
| Done, help under Save as | muted "Moves the file out of Lectrice to a folder you pick, such as Music." | — |
| Moving (other drive, can take seconds) | "Moving to Music…" (indeterminate) | — |
| Saved | ✓ "Saved to Music" · path in mono, `.8125rem`, middle-ellipsis: Linux `~/Music/Designing Calm Software - Heart.m4b`, Windows `C:\Users\Sam\Music\Designing Calm Software - Heart.m4b` | primary "Show in folder" · text "Export again" |
| Save failed | err box "Couldn't save there. The file is still in Lectrice." (no-space variant: "There isn't enough space on that drive. The file is still in Lectrice.") | "Save as…" again |
| File gone (Show in folder after the user deleted/moved it) | err box "The file isn't there any more. It may have been moved or deleted." | text "Export again" |
| Cancelled | "Export cancelled." + the idle controls | — |
| **ffmpeg missing (Linux)** | info box (`bg2`, 1px `line`, radius 8px): bold "Exporting needs FFmpeg" · "Lectrice uses the free FFmpeg program to make the audiobook file. Install it, then restart Lectrice." · label "Fedora" + code `sudo dnf install ffmpeg-free` + "Copy" · label "Ubuntu, Debian, Mint" + code `sudo apt install ffmpeg` + "Copy" · muted "Other Linux: install “ffmpeg” with your package manager." | Copy → "Copied" for 2 s. The Start button is not shown |
| ffmpeg can't make M4B (Linux) | same box, bold "Your FFmpeg can't make M4B files" · "It's missing the AAC encoder or the M4B format. Install your distribution's standard ffmpeg package, then restart Lectrice." + the same commands | Copy |
| Export broken (Windows; bundled ffmpeg missing) | err box "Exporting isn't available: part of Lectrice is missing. Reinstall Lectrice to fix it." | — |

Toast copy (option C): "Audiobook ready" · "Designing Calm Software · 8 h 10 min" · "Save as…" · "Show in folder" · ✕
(`aria-label="Dismiss"`). Stopped variant: err-styled title "Export stopped" · "Designing Calm Software: the disk is
full." · "Open book". Save as from the toast behaves as in the panel (the toast then shows "Saved to Music" + "Show in
folder").

Windows/Linux notes: "Save as…" opens the **native** save dialog (Explorer style / GTK file chooser), default folder
Music, file type "Audiobook (*.m4b)". "Show in folder" is the label on both systems (Explorer opens with the file
selected; on Linux the file manager opens the folder, and selects the file where it can).

## 6. UX4 · About & licenses

### Option A · "About tab in the settings dialog" (recommended, goes with UX2-C)

The dialog's second tab. Top to bottom: name + tagline · version line + "Copy details" · two links · credits · the GPL
note · the license list with "Show text" per row (expands inline, its own scroll area, no visible scrollbar).

### Option B · "Classic About box"

A small modal (`28rem`) like most desktop apps' "About": name, tagline, version, credits in three lines, and buttons
"Licenses…", "GitHub", "Close". "Licenses…" opens a second, larger modal (`40rem`) with the list and texts. Opened from
"About Lectrice" in the settings dialog/page and from a small "About" text button in the library header.

### Option C · "About page"

A full page (`#/about`) in the reading look: big name, version, a few paragraphs of credits in the serif, then the
license list as an accordion. Reached from the settings page. Pairs with UX2-A.

### Content (all options)

- "Lectrice" (1.25rem 600) · muted "Reads PDFs aloud, locally".
- "Version 0.1.0 · core and UI 0.3.0 · Linux x64" (Windows: "Windows x64") · secondary "Copy details" → "Copied"
  (copies the same line; handy for bug reports).
- Links (open in the browser, with ↗): "Newer versions on GitHub" · "Source code on GitHub".
- Credits (plain text):
  - "Voice: Kokoro 82M by hexgrad (Apache-2.0), run with sherpa-onnx by k2-fsa (Apache-2.0)."
  - "PDF text: PDFium (BSD-3-Clause)."
  - Linux: "Audiobook files: your system's FFmpeg." · Windows: "Audiobook files: FFmpeg (LGPL-2.1), included. Its source
    code and our build script are attached to each release."
- GPL note (info box): "Lectrice includes espeak-ng, licensed under the GNU GPL version 3. The complete source code is on
  GitHub (kia-salvati/lectrice-desktop and kia-salvati/lectrice) at the tag of this version."
- License list (rows: component · license · text button "Show text" / "Hide text"):
  Lectrice — MIT OR Apache-2.0 · Kokoro 82M model and voices — Apache-2.0 · sherpa-onnx — Apache-2.0 ·
  espeak-ng and espeak-ng-data — GPL-3.0 · onnxruntime — MIT · PDFium — BSD-3-Clause and others ·
  FFmpeg (Windows only; hide the row on Linux) — LGPL-2.1-or-later · Tauri and its plugins — MIT OR Apache-2.0 ·
  React — MIT · last row "All other Rust and npm packages (312)" — "various" — text button "Open full list ↗".
  Mock license texts: one short placeholder paragraph each ("The full license text is shown here.") plus, for MIT, the
  standard MIT text (public text, fine to include).

## 7. Questions for the user (few)

1. Do you agree with **C for UX3**, which needs a small addition so the app can see exports of all books (for the toast)?
   If not, A is the same panel without the toast.
2. The ffmpeg message says "**restart Lectrice**" after installing. A "Check again" button instead would need the app to
   look for ffmpeg again while running (small extra work in D6). Worth it?
3. Paths: this brief and the options file live in `lectrice-desktop/docs/` and `lectrice-desktop/design/` (as the
   orchestrator asked), while the desktop CLAUDE.md and plan D5 say `../lectrice/docs` and `../lectrice/design`. Which
   one should be the rule from now on?

Notes for Opus (wiring, not for the user): D6 says "export a chapter range", but the HTTP export route takes only
`voiceId`, `format`, `readSkipped` (whole book, 1×). This brief designs whole-book export only. The "about 8 h of audio"
line comes from the frontend's existing chars → time estimate. "Where do I get it?" and the license "Open full list"
need entries in `open_link`'s fixed list (or an opener call for the bundled licenses file).

---

# Build instructions for Fable

## 8. The file

- **One self-contained local file:** `design/2026-10-24-desktop-ux-options.html`.
  **Never a published Artifact.** No external assets, no CDN, no fonts from the web (system fonts only, as the app).
  All CSS and JS inline. No real network calls.
- Open with `xdg-open design/2026-10-24-desktop-ux-options.html`.
- Placeholder text only from §2. **No text from the user's books.**
- **No visible scrollbars anywhere** (page, frames, dialog bodies, license text): on every scroll container set
  `scrollbar-width: none` and `::-webkit-scrollbar { display: none }`. Scrolling with wheel, touchpad and keyboard
  must still work (check it).

## 9. Prototype chrome (not part of the app)

Copy the pattern of `../lectrice/design/2026-10-23-chapter-options-v2.html` (`.top` bar, pill tabs, `.tools`, `.note`).

- **Top bar** (`bg2`, 1px bottom `line`): "Lectrice Desktop · UX options" · item tabs **UX1 · UX2 · UX3 · UX4** · option tabs
  **A · B · C** (the recommended one carries a small "Recommended" tag in `fg2`) · **State** `<select>` (the states of
  the current item/option, names as in §12) · **Size** 1280×800 / 900×700 · **Theme** System / Light / Dark ·
  **System** Linux (GNOME) / Windows 11 · **Fit to screen** checkbox (on by default).
- A `<details>` note per option: the option's description and "why" from §3–§6 (copy the text), and for the recommended
  one the reason in one line.
- **Simulate** drawer (only for items with live states): buttons "Lose internet", "Damage a part", "Damage it again",
  "Disk full", "Engine fails", "ffmpeg missing", "ffmpeg without AAC", "Export: disk full", "Delete the saved file".
- **Deep links** so screenshots are exact: the hash holds everything, e.g.
  `#ux=1&opt=a&state=downloading&size=1280&theme=dark&os=linux&fit=0&shot=1`. Changing any control updates the hash;
  loading a hash restores the view. `shot=1` hides the top bar and drawer and puts the window frame at 100 % at the top
  left of the page with no margin, so a headless browser of exactly the window size captures only the window.
- `theme` sets `data-theme` on `<html>` (System removes it).

## 10. The window and the app's look

### 10.1 Window frame

- Outer size exactly **1280×800** or **900×700** CSS px, **including** the title bar. With "Fit", scale it down with
  `transform: scale()` to fit the stage (never up).
- **Fake native title bar** (prototype-only colours; these imitate the OS, they are not app tokens):
  - Windows 11: height 32px; light `#f3f3f3` / dark `#202020`; title "Lectrice" left, 12px from the edge, 12px, `#1b1b1b`
    / `#ffffff`, Segoe UI if present; three 46×32 buttons on the right (minimise "—", maximise "☐", close "✕", glyphs
    10px, close hover `#c42b1c` with white glyph). Window corners radius 8px, 1px border `#d0d0d0` / `#3a3a3a`.
  - Linux (GNOME): height 36px; light `#ebebeb` / dark `#303030`; title "Lectrice" centred, 600 14px, `#2e2e2e` /
    `#ffffff`; one 24px round close button 6px from the right (bg `rgba(0,0,0,.08)` / `rgba(255,255,255,.1)`, "✕" 10px).
    Corners radius 12px top, 0 bottom; 1px border `rgba(0,0,0,.15)` / `rgba(255,255,255,.1)`.
  - The title bar follows the **Theme** control (Dark → dark title bar).
- Below the title bar: the app's content area (`background: var(--bg)`), which is where all app CSS lives.

### 10.2 Tokens (copy exactly; from `frontend/src/styles/tokens.css`)

```css
:root {
  --bg: #ffffff; --bg2: #f3f3ef; --fg: #1c1f24; --fg2: #5b636d; --line: #d3d3cd;
  --accent: #1d5fae; --on-accent: #ffffff;
  --hl: #ffe58f; --hl-fg: #1c1f24;
  --err-bg: #fbe7e5; --err-fg: #8b1a12;
  --serif: Charter, "Iowan Old Style", Georgia, "Times New Roman", serif;
  --sans: system-ui, -apple-system, "Segoe UI", Roboto, Ubuntu, Cantarell, sans-serif;
  --mono: ui-monospace, "SF Mono", "Cascadia Code", "Source Code Pro", Menlo, Consolas, "DejaVu Sans Mono", monospace;
  color-scheme: light;
}
/* Dark: put this block under @media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) { … } }
   and again under :root[data-theme="dark"] { … } (the pattern of chapter-options-v2.html). */
:root[data-theme="dark"] {
  --bg: #121417; --bg2: #1c1f24; --fg: #e8e6e1; --fg2: #a8adb5; --line: #363a41;
  --accent: #8ab8ff; --on-accent: #0b1a33;
  --hl: #4d4214; --hl-fg: #fff6d8;
  --err-bg: #44181a; --err-fg: #f4b1ad;
  color-scheme: dark;
}
```

**No new colour tokens.** Measured contrast (all pass 4.5:1): `fg2` on `bg2` 5.47 (light) / 7.33 (dark); `accent` on
`bg2` 5.72 / 8.17; `err-fg` on `err-bg` 7.84 / 8.44; `on-accent` on `accent` 6.36 / 8.58. `line` is 1.5:1, so it is
only for borders and progress tracks, never for text or as the only sign of a state.

### 10.3 Type and spacing

- Sans everywhere (`--sans`); serif only for the sample line (italic, 1.125rem, line-height 1.5); mono for commands and
  paths (`.8125rem`).
- Sizes: page/dialog heading 1.25rem 600 (like the drop zone title); card/section name 1rem 600; body .875rem
  line-height 1.5; meta/help .8125rem `fg2`; library header as today (brand 1rem 600, tagline `fg2`, .875rem).
- Spacing steps only: .25 .35 .5 .65 .75 1 1.5 2 3 rem. Radii: buttons/inputs 6px, info/err boxes 8px, popover 10px,
  cards/dialogs/toasts 12px, pill 999px. Borders 1px `line`. **No shadows** (the app uses none); separation comes from
  `bg2` surfaces, borders and the dialog backdrop.

### 10.4 Components (reuse first)

- **Buttons:** copy `.button`, `.primary`, `.iconButton`, `.play` from `frontend/src/styles/controls.module.css` exactly.
  **Text button** (new, small): no border, no background, `accent` text, padding `.4rem .5rem`, underline on hover.
  **Danger** variants: text button with `err-fg`; dialog primary "Delete"/"Cancel export" = `.button` with
  `background: var(--err-fg); color: var(--bg); border-color: transparent` (contrast 7.84 light / ≥ 8 dark).
- **Library header + drop zone + recent list + StatusBanner:** copy the web app's CSS (`LibraryPage.module.css`,
  `DropZone.module.css`, `RecentDocumentList.module.css`, `StatusBanner.module.css`). Add at the header's right end
  (`margin-left: auto`) a text-style button with a gear icon + "Settings" (UX2-C/A) and, for UX4-B, an "About" text
  button before it.
- **Reader:** the reader page, pill and popover as in the web app (copy `MiniPlayer.module.css`,
  `PlayerPopover.module.css`, `ExportPanel.module.css`); reading text = four neutral placeholder paragraphs in the serif
  (write them yourself about gardens or software, nothing from any book). The popover gets "Settings…" next to
  "Open another PDF…".
- **Radio card (UX1):** `<label>` wrapping a real `<input type="radio">` (visible, accent-colored via `accent-color`),
  padding 1rem, radius 12px, 1px `line`, `bg`. Hover: border `fg2`. Selected (`:has(input:checked)`): 2px `accent` border
  (keep size by using `outline` or adjusting padding) and background `bg2`. Inside: name (1rem 600), sizes (.8125rem
  `fg2`), one-line note (.875rem).
- **Progress:** big (UX1): 6px track `line`, fill `accent`, radius 3px, `role="progressbar"` with `aria-valuetext`
  ("142 MB of 350 MB"). Small (strips, cards): 4px like the recent list's `.track/.fill`. Indeterminate: a 30 % fill
  sliding (1.2 s linear loop); static at 30 % under `prefers-reduced-motion`.
- **Info box:** `bg2`, 1px `line`, radius 8px, padding .75rem 1rem, an info icon (circle "i") in `fg2`.
  **Err box:** `err-bg`/`err-fg`, radius 8px, same padding, warning icon.
- **Command row:** label (.8125rem `fg2`) above a row: `<code>` block (mono, `bg`, 1px `line`, radius 6px, padding
  .35rem .5rem, flex 1, `user-select: all`, never wraps; it scrolls sideways without a visible scrollbar if needed) +
  `.button` "Copy" (→ "Copied" 2 s; real `navigator.clipboard.writeText` in try/catch; on failure select the text).
- **Modal dialog:** native `<dialog>` with `showModal()` (built-in focus trap and Escape). `bg`, 1px `line`, radius
  12px, padding 1.25rem; backdrop `rgba(0,0,0,.35)` light / `rgba(0,0,0,.55)` dark. Header: title 1.25rem 600 + ✕
  icon button (32px). Buttons right-aligned, gap .5rem, primary last. Settings dialog (UX2-C): `44rem` wide, max height
  `min(34rem, 100% - 4rem)`; left list `11rem`, items as `.button`-height rows, selected = `bg2` + 600; body scrolls on
  its own. At 900×700: the list becomes two pill tabs above the body (like the prototype tabs).
- **Toast (UX3-C):** `bg2`, 1px `line`, radius 12px, padding .75rem 1rem, `22rem`; title 600 + ✓ in `accent`; meta line
  `fg2`; buttons row; ✕ top-right. `role="status"`. Slides in 150 ms (none under reduced motion).
- **Sample card (UX1 ready):** `bg2`, radius 12px, padding 1rem; row: 48px `.play` button (play / pause / spinner =
  the app's `WaitIcon`) + text column (voice name 600; serif sample line).
- **Icons:** inline SVG 24×24 viewBox, `currentColor`, the style of `components/icons/icons.tsx` (copy Play, Pause,
  Wait, More, List, Check, Close, Chevron). New ones in the same style (2px stroke or solid, no library): gear, folder,
  copy (two squares), external-link arrow (↗), info (circle i), warning (triangle !), download (arrow into tray).

## 11. Screens per item and option

Each item/option renders inside the window frame. Unless said otherwise the background screen is the library with the
three placeholder books (progress 34 %, 12 %, none).

- **UX1-A:** the library header, then the setup column (`34rem`, centred, top margin 3rem, solid 1px `line` border,
  radius 12px, padding 2rem 1.5rem, `display: grid; gap: 1rem`). Cards side by side (`grid-template-columns: 1fr 1fr`;
  one column when the column is under 30rem). Buttons stacked centred: primary, then a row with "Import from file…" ·
  "Not now, just read". After start, the progress block replaces cards + hint; ready replaces it with the sample card.
- **UX1-B:** no library header; the content area shows only the wizard panel (`36rem`, centred vertically, same card look) with
  the step line at the top ("1 Welcome · 2 Choose · 3 Get the voice", current = 600 `fg`, others `fg2`), and a footer
  bar (border-top `line`, padding-top 1rem): "Back" (`.button`, left; hidden on step 1) and the primary (right).
  Step 1 copy: h1 "Lectrice reads your PDFs aloud" + three lines with icons: "Cleans up the text: no running headers,
  page numbers or footnotes." · "Reads with a natural voice that runs on this computer." · "Works offline. Your books
  never leave this computer." · primary "Choose a voice" · text "Not now, just read". Step 2: stacked radio cards (rows)
  + hint + "Import from file…"; primary as UX1. Step 3: the progress states and ready.
- **UX1-C:** the normal library; above the drop zone a card (`40rem`, `bg2`, radius 12px, padding 1rem 1.25rem):
  bold "Lectrice needs a voice to read aloud" + the intro sentence; two compact radio rows (radio · name 600 · "350 MB" ·
  note in `fg2`); a row with the primary Download button + "Import from file…". After start the card is removed and the
  strip (§3 "Elsewhere") shows under the header with "Pause" added; "Details" re-opens the card in progress mode; ready
  → strip "The voice is ready." + secondary "▶ Hear it" (plays the fake sample in place) + ✕.
- **UX1, all:** state "Reader without a voice" shows a reader with the pill (play disabled, "No voice installed") and the
  popover open showing "No voice yet." + "Get the voice…".
- **UX2-A:** library header with "← Library" + page; left list `12rem` / top tabs at 900; content `40rem`.
- **UX2-B:** a reader with the popover open in the "Voice model" sub-view (header: ← icon button + "Voice model");
  second state shows the library with the same panel anchored under the header gear.
- **UX2-C:** a reader (playing: pill pause icon, status "Ch. 3 · p. 41") with the settings dialog open on "Voice model".
- **UX3-A/C:** a reader with the popover open on the export section in the chosen state. UX3-C adds the toast frames:
  over the library (1280: bottom-left) and over a reader at 900 (above the pill, centred).
- **UX3-B:** a reader with the export dialog open; the popover row "Export audiobook…" shown in one frame.
- **UX4-A:** the settings dialog on "About" (over the library). **UX4-B:** the small About box, then the licenses modal.
  **UX4-C:** the About page.
- **Linux vs Windows (System control):** paths, the "Linux x64"/"Windows x64" line, the FFmpeg credit/row, title bar,
  and the export error states (ffmpeg states only on Linux; "part of Lectrice is missing" only on Windows; the State
  select lists only what fits the chosen system).

## 12. States list (the State `<select>` values)

- UX1: `choose`, `selected`, `starting`, `downloading`, `paused`, `offline`, `retrying`, `failed-checksum`,
  `failed-http`, `no-space`, `verifying`, `engine-loading`, `engine-failed`, `ready`, `sample-playing`,
  `import-checking`, `import-wrong`, `import-unreadable`, `library-no-voice`, `library-downloading`, `library-paused`,
  `library-failed`, `reader-no-voice`. (B adds `welcome`.)
- UX2: `normal` (Full in use, Smaller not downloaded), `both-installed`, `downloading`, `paused`, `no-space`,
  `switching`, `confirm-switch`, `confirm-delete`, `delete-refused`.
- UX3: `idle`, `queued`, `waiting-model`, `running`, `confirm-cancel`, `disk-full`, `failed`, `done`, `moving`,
  `saved`, `save-failed`, `file-gone`, `cancelled`, `ffmpeg-missing` (Linux), `ffmpeg-no-aac` (Linux),
  `export-broken` (Windows); C adds `toast-ready`, `toast-saved`, `toast-stopped`, `toast-narrow`.
- UX4: `about`, `license-open` (one text expanded), `copied`. B adds `licenses-modal`.

## 13. Faked interactions

- **Download (UX1, UX2):** picking a card enables Download; Download runs a timer: 3 s "Starting…", then fake speed
  25 MB/s (so 350 MB takes ~14 s; numbers shown as if 2.1 MB/s with a fake "time left" counting down proportionally),
  Pause/Resume/Cancel work (Cancel returns to the choice with the card still picked). End → 1.5 s "Checking the
  download…" → 1.5 s "Unpacking…" → 1.5 s "Starting the voice…" → ready. The Simulate buttons jump into their states
  (Lose internet: countdown "Trying again in 30 s" ticking; "Try now" resumes). "Not now, just read" → library with the
  no-voice strip. "Meanwhile, open a PDF" → library with the downloading strip, still advancing.
- **No space:** the free-space line comes from one variable (`freeMb`, default 23 400; "Disk full" sets 610) so
  the "Smaller fits" line appears only when 505 ≤ free.
- **Sample:** play → 1 s spinner → pause icon for 4 s (no audio) → back to play. Under reduced motion no spinner
  rotation.
- **Import / Save as:** clicking shows a small **labelled fake system dialog** ("System file dialog — mock") drawn in
  the title-bar style of the chosen system: a list with two entries and "Open"/"Save" + "Cancel". For import: entry 1 =
  `kokoro-int8-multi-lang-v1_0.tar.bz2` (→ checking → ready), entry 2 = `holiday-photos.zip` (→ wrong file). For save:
  the folder list "Music · Desktop · Documents" with the default name prefilled; Save → "Moving to Music…" 1.5 s →
  saved. Cancel → nothing changes.
- **Export:** Start → queued 1 s → running, fake progress over ~15 s → done. Cancel asks first. "Show in folder" →
  a muted inline note "(Opens the file manager.)" for 2 s; in `file-gone` it shows the err box.
- **Settings:** gear / "Settings…" / **Ctrl+,** open the dialog (or page); Escape/✕ closes; "Use this" (with an
  export of the other model running → confirm) → 2 s "Switching…" → the cards swap state; Delete → confirm → card
  becomes "Not downloaded".
- **About:** "Copy details" copies the version line; "Show text" toggles; links show the inline note "(Opens in your
  browser.)" instead of navigating.
- Everything keyboard-reachable; visible focus = the app's `:focus-visible` outline. Live regions: one polite region
  for download/export progress text (update its text at most once a second).

## 14. Checklist (Fable ticks it in `docs/progress/D5b.md`)

- [ ] One file, opens offline, no network requests, no published Artifact, no book text.
- [ ] Every item has its options A, B, C; each option shows all its states from §12; the recommended one is marked.
- [ ] 1280×800 and 900×700 both work for every state (no clipping, no horizontal scroll, the toast doesn't cover the pill).
- [ ] Light and dark correct (tokens; title bar follows); System follows the OS setting.
- [ ] Windows and Linux variants: title bar, paths, version line, FFmpeg row/credit, export error states.
- [ ] No visible scrollbar anywhere, and every overflowing area still scrolls (wheel + keyboard).
- [ ] Copy matches §3–§6 word for word (numbers: 350/384/132/173/934/505 MB).
- [ ] Radio cards are real radios; dialogs are `<dialog>` with Escape; progress has `aria-valuetext`; buttons say what
      they do ("Download 350 MB", "Export whole book (M4B)").
- [ ] Deep links restore exactly; `shot=1` shows only the window.
- [ ] Reduced motion: no slides, no spinning.
- [ ] Only the tokens of §10.2; no shadows; no new colours except the prototype-only title-bar ones.

## 15. Screenshots

Save to `design/screens/desktop-*.png`, made with headless Chrome at the
window size and `shot=1`, e.g.:

```
google-chrome --headless=new --disable-gpu --host-resolver-rules="MAP * ~NOTFOUND" \
  --window-size=1280,800 --virtual-time-budget=3000 \
  --screenshot=design/screens/desktop-ux1-a-choose-light.png \
  "file://$PWD/design/2026-10-24-desktop-ux-options.html#ux=1&opt=a&state=choose&size=1280&theme=light&os=linux&shot=1"
```

Name: `desktop-ux<n>-<opt>-<state>-<theme>[-900][-win].png` (Linux and 1280 unless marked). The set:

- UX1: `a-choose-light`, `a-selected-light`, `a-downloading-light`, `a-downloading-dark`, `a-paused-light`,
  `a-offline-light`, `a-failed-checksum-light`, `a-no-space-dark`, `a-ready-light`, `a-ready-dark-900`,
  `a-import-wrong-light`, `a-library-downloading-light`, `a-reader-no-voice-dark`, `b-welcome-light`,
  `b-selected-light-900`, `c-choose-light`, `c-library-downloading-dark`, `a-choose-light-win`.
- UX2: `a-normal-light`, `b-normal-dark`, `c-normal-light`, `c-both-installed-dark`, `c-downloading-light-900`,
  `c-confirm-switch-light`, `c-confirm-delete-dark`.
- UX3: `a-idle-light`, `a-running-dark`, `a-done-light`, `a-saved-light`, `a-saved-light-win`, `a-ffmpeg-missing-light`,
  `a-ffmpeg-missing-dark-900`, `a-disk-full-light`, `b-done-light`, `c-toast-ready-light`, `c-toast-narrow-dark-900`,
  `a-export-broken-light-win`.
- UX4: `a-about-light`, `a-license-open-dark`, `a-about-light-win`, `b-about-light`, `b-licenses-modal-dark`,
  `c-about-light-900`.

When done: list the screenshot paths and the `xdg-open` command in `docs/progress/D5b.md`, plus anything where the
brief was silent and what you did.
