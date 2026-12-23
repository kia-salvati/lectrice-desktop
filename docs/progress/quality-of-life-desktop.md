# Quality-of-life features, desktop part

Spec: main repo `docs/2026-12-23-quality-of-life-spec.md`. Branch `feature/quality-of-life`, built against the core
worktree `lectrice-core-features` through the local `.cargo/config.toml`; the pins are unchanged.

## D1: awake during an export, and a notification at the end (2026-12-23)

**Built**

| Part | Where |
|---|---|
| Ports `SleepInhibitor` (`hold(reason)`), `PowerSource`, `Notifier` | `lectrice-desktop-infra/src/platform/power.rs`, `notice.rs` |
| Linux adapters | `platform/linux/power.rs`, `linux/notifications.rs` (D-Bus with `zbus`, `/sys/class/power_supply`) |
| Windows adapters | `platform/windows/power.rs`, `windows/notifications.rs`, new small crate `lectrice-desktop-winpower` |
| The rules | `src-tauri/src/export_watch.rs`: one thread, woken by every write of an export record, and every 10 s while an export runs (for the cable) |
| Choice per system | `src-tauri/src/composition/platform.rs` |
| For the page | command `export_awake` and event `export-awake`: `"notNeeded"`, `"awake"`, `"onBattery"`, `"unavailable"` |

The hold ends when no export runs (done, failed, paused, cancelled, waiting, deleted, engine swapped), on battery, on
quitting (first thing) and with the process. A notice is sent for an export that is done, failed or stopped by a full
disk while the window isn't in front. It shows the book's title (spec §12); the log has ids and states only.

**Where the spec was wrong**
- "`keepawake` asks both logind and the screen saver": as we called it, it asked only logind for `idle`. KDE 6.6 keeps the
  **screen** on for that too (`policiesInLogindWhat`), and GNOME's power plugin never looks at it, so nothing was held
  there. Now the desktop's own service is asked first: GNOME's session manager (suspend only), then
  `org.freedesktop.PowerManagement` (KDE, Xfce), then logind for a bare window manager.
- On Windows `keepawake` uses `SetThreadExecutionState`, which belongs to a thread and is put back to "the state before":
  with two holds, or when another thread lets go, it ends too early or never. A power request belongs to the process.
- The phone helper has the same rule (its hold says "the display may still turn off"), so it uses the same new adapters.
  `keepawake` is gone, and six packages with it.
- `tauri-plugin-notification` isn't in the local cargo cache; `zbus` and `windows` were already in the tree.

**Crates:** no new downloads. `zbus` (MIT), `windows` (MIT OR Apache-2.0) and `gtk` (MIT) became direct dependencies at
the versions Tauri already uses.

**Proven on Linux (Fedora 44, KDE Plasma 6.6.4, WebKitGTK 2.54.1)**

In a sandbox: own data folder, session bus, virtual display and silent sink; pretend desktop services on that bus and a
pretend `/sys/class/power_supply`; the real app with the real voice exporting invented test PDFs.

| Case | What the services saw |
|---|---|
| Export starts / done | hold taken / given back |
| Cable pulled / plugged in | given back at the next look, at most 10 s later / taken again |
| Pause, continue, cancel | given back, taken, given back |
| `kill -9` during an export | the bus dropped the hold with the connection, within a second |
| Quit during an export | given back while the process was still there |
| GNOME's service instead of KDE's | asked for "suspend" only (flag 4) |
| No desktop service | logind took it |
| Done, another window in front | one notice, title and length; pressing it brought Lectrice to the front (Wayland and X11) |
| Done, Lectrice in front | no notice |

On the real desktop: the adapter's hold showed up in KDE's power service after KDE's own 5 s delay as `sleep` (not
`idle`, so the screen is left alone) and was gone 0.2 s after `kill -9`. This laptop was never put to sleep and no
setting was changed.

**Not proven:** a real GNOME or Xfce (GNOME read in its sources), a real computer that stays awake over its sleep time,
a notice drawn by a real desktop, and everything on Windows, which only compiles (clippy for the Windows target).

**On a Windows PC:** `powercfg /requests` lists Lectrice under SYSTEM during an export and no longer after pausing,
unplugging or ending it in Task Manager; a notice from the installed app, and its button brings the window to the front.

## Does the computer sleep while a book is read aloud? (question 2 of the spec)

**Linux: nothing keeps it awake.**
- Tested: 48 s of a book playing (the sound server had the running stream) with `org.freedesktop.ScreenSaver`,
  `PowerManagement`, GNOME's session manager and the portal watched, and `systemd-inhibit --list` compared: no request.
- Counter-test with the same WebKitGTK and a small page: an `Audio` element asked for nothing, a `<video>` with sound
  asked `ScreenSaver` for a hold at once and gave it back at the end. The page plays through an `Audio` element.
- WebKit's source says the same: `HTMLMediaElement::shouldDisableSleep` answers "none" unless it plays video with sound.
- Likely, not seen: the computer really falls asleep in the middle of a book when the desktop's automatic sleep is on.
  A hold by the phone helper or another app hides it.

**Windows: probably stays awake, not tested.** Chromium, which WebView2 is built on, takes a power request while a page
is audible (`MediaWebContentsObserver`, "Playing audio"). Microsoft's `PowerSetRequest` page: on Modern Standby computers
running on battery such requests end 5 minutes after the sleep time.

The user decided that Lectrice keeps the computer awake while a book is playing; see below.

## The window's colours before the page's first paint (2026-12-23)

With the dark theme the web view showed its own near-white (`#f5f5f5` in the measurements) until the page painted.

**Chosen: the window opens in the page's background colour**, not "show it once the page has loaded". It appears as
early as before, needs no time limit, and also appears when the page is slow or broken. Waiting for the page would make
every start look slower, and the web view could still show its own colour in its first frame.

- `src-tauri/src/window_look.rs`: the window is made hidden, gets its colours and is shown in the same step of the start.
- The theme is the system's, or the one picked in the page. The page's own setting can only be read once the page runs,
  so the shell keeps a copy (`window.json` in the data folder), told by the new command `window_theme`.
- The window-state plugin no longer decides whether the window is shown.
- **Title bar:** the picked theme also goes to the window. Windows draws a dark or light bar, and so should GNOME, where
  the app draws its own. KDE draws the bar in the system's colours whatever the app says; following there would take
  KDE's own window palette protocol, which our toolkit doesn't speak.

**Measured** in the sandbox with about 70 pictures a second (Wayland):

| Start | Text area |
|---|---|
| Before, system dark | fades in near-white (up to `#f5f5f5`), then `#121417` |
| Now, system dark | only shades of `#121417` |
| Now, "Dark" picked, system light, next start | only shades of `#121417` |
| Now, system light | white, as before |
| Now, the page's process killed again and again | the dark window appears all the same |
| First picture with the window, three starts each in turn | before 0.75–0.81 s, now 0.70–1.18 s (0.73 s in the middle) |

Also tried: Dark, the system changing meanwhile (Dark stays), back to System, the system changing again (the page
follows). A second start behaves as before my change: Lectrice comes to the front on Wayland; under X11 on KWin the
other window stays in front, before and after.

**Until the page calls `window_theme`** (at its start and at each change of the setting), only the system's theme is
followed. Tested with that call added to a copy of the page.

**On a Windows PC:** no white flash with a dark system and with "Dark" picked, also with a window that was maximised;
the title bar follows; the window appears where it was closed.

## Gates

fmt; clippy `-D warnings` for Linux and for the Windows target; `cargo test --workspace`.

## Awake while listening: the contract with the page (2026-12-23)

Settings → Reading: "Keep the computer awake while listening", "Only while it is plugged in.", on at first (spec §12).
The page keeps the switch and says two things; plug, hold and release are the shell's part.

**Command `listening_state({ playing: boolean, stayAwake: boolean })`**, answers nothing.
- `playing`: the person wants to hear the book: also while a sentence's audio is being prepared and between two
  sentences. False when paused, at the end of the book, after the sleep timer, after a failure, and when the book is closed.
- `stayAwake`: the switch.
- Send it **at once when either changes**, and **again every 20 s while `playing` is true**. A page that says nothing
  for 90 s counts as gone: that is how the hold ends when the page's process dies or hangs. A reload ends it at once.
- No care for short gaps is needed: after `playing: false` the shell waits 5 s before it lets go. The switch turned off
  lets go at once.
- An export's hold is separate; nothing here changes it.

## D2: PDFs opened from outside: the contract with the page (2026-12-23)

"Open with Lectrice" reaches the shell as arguments, of the first start or of a second one. The shell checks them,
keeps the paths to itself and gives the page tokens. Written before the code, so both sides can build on it.

| | |
|---|---|
| Event `opened-files` | No payload. New files are waiting: call `take_opened_files`. |
| Command `take_opened_files()` | Answers `[{ token: string, name: string, sizeBytes: number }]` in the order they came, `[]` when none wait. **Each file is handed out once**: the answer must go into the queue, never be dropped. |
| Command `import_opened_file({ token, requestId })` | Reads and adds that file. Answers what `POST /api/documents` answers: `{ document, alreadyInLibrary }`. A token works once. |
| Cancel | `DELETE /api/requests/{requestId}`, as for an upload. It may come before the import does, and answers once nothing is left of it. |

- **At the start of the page:** listen to `opened-files` first, then call `take_opened_files` once; after that, once per
  event. Files opened before the page was there wait, so nothing is lost or taken twice. Take them outside of anything
  that is thrown away and run again (a React effect in development, for example).
- `add(sources)` gets one source per file: `name` is the file's `name`, `load(signal)` makes a `requestId` (letters,
  digits and `-`, at most 64; `newRequestId()` fits), calls the command, and on abort sends the cancel and throws the
  `AbortError`, as `requestCancellable` does.
- **Failures** are rejected in the shape of the HTTP errors, `{ error: { name, code, message, … } }`:

| Name | Means | The page's own words for a dropped file |
|---|---|---|
| `FileUnreadable` | gone, moved, no longer a normal file, not readable, or the token was used | `FileGone` |
| `UploadMissingFile` | empty | `FileEmpty` |
| `UploadTooLarge` | over the upload limit | `FileTooLarge` |
| `PdfInvalid` | no PDF | `FileNotPdf` |
| `RequestCancelled` | cancelled | – |
| others | as for an upload | – |

- **What never reaches the page:** folders, devices, pipes, addresses, options (`-…`), names that don't exist, and any
  path. A file that isn't a PDF does reach it, so the report can name it.
- **How many:** the page keeps its limit of 50 and its "left out" text; the shell hands out what came, up to 1,000.
- The shell brings the window to the front itself. Which screen to show is the page's part (spec §13).

# Second part (2026-12-23)

**Awake while listening:** `src-tauri/src/keep_awake.rs`. `PoweredHold` is the hold for one reason (export or listening),
there only while wanted and plugged in; `ListeningWatch` believes the page for 90 s at a time.

**Page pictures (feature 7):** drawn by the worker program only, with the core's limits; a build that reads PDFs in the app
offers none. App and worker are one build: both build scripts make the worker right before the app and pack both. A worker
that answers nothing at all (another build's, or one that can't run here) is told as "Lectrice's PDF reader is missing.
Reinstall Lectrice.": after `PdfReadFailed` the worker is asked something that can't crash it (`BlamingPdfReader`). That
costs nothing while everything works. If the packages are updated while the app runs, the same message can come until
Lectrice is started again.

**PDFs from outside (D2):** `open_files.rs` checks the arguments and reads the files, `commands/opened.rs` hands them to the
core's own upload route, so cancelling, waiting for an engine and the errors are the same as for a dropped file.
- *The spec's `.desktop` file would have made Lectrice the PDF app on some systems.* Where nobody chose one, GNOME's
  library takes the first name of the list, and `Lectrice.desktop` comes before `okular…` (tried with `gio`). So the
  offer is an entry of its own, `zz-lectrice-pdf.desktop`, hidden from the menu, with KDE's lowest preference: now it is
  the default only when no other PDF app is there, which the spec accepts.
- The AppImage's own entry names no PDF type for the same reason. A relative name doesn't work with the AppImage (its
  start script changes the folder); both are in the README.
- Windows: `src-tauri/windows/installer-hooks.nsh` instead of Tauri's `fileAssociations`; only our own keys and one value
  under `.pdf\OpenWithProgids`, removed by the uninstaller.
- A file name that isn't valid text works at the first start only: the single-instance plugin sends text.

**Backup (D3):** `backups.rs` and `commands/backup.rs`, as in the page's contract. Checked by size before reading, the bytes
are held under a token, a failed restore can be tried again, and quitting ends one between two books. The file is
written under an unused name beside its target and renamed, for the user only.

**The "floods" test:** the helper is quick, the test is slow. It must send 131,000 pings before 16 MB of answers wait;
an unoptimized build needs 8.5 s for that (59 µs each) and the helper then ends the session within 10 ms. The test now
has 90 s for sending, and also proves that this limit ended the session and nothing earlier did.

## Everything together in the real window (2026-12-23)

The app from the rpm of this branch (core at `a9bc388`, the page of the same commit), in a sandbox of its own with a virtual
display, a silent sink, pretend desktop services and a pretend power supply.

| Checked | Result |
|---|---|
| Started with `…/Mein Bücher/100 % garden.pdf` | the book opens by itself |
| Second start with relative names, a text file, a missing file and a folder, while a book is open | two books added, the reader stays, a card tells that 1 of 3 could not be opened and names `notes.txt` |
| Second start with one file while a book is open | its book opens |
| "See page" | the page, drawn by the worker in 0.1 s |
| Play / Pause | hold "Reading a book aloud" / given back after 5 s |
| Cable pulled and plugged in while playing | given back within 10 s / taken again |
| Playing and exporting | two holds; the switch turned off ended only the one for listening, at once |
| The page's process killed while playing | the hold for listening went after 85 s, the export's stayed |
| The line in the export section | "The computer stays awake…", and "On battery…" without the cable |
| Dark picked in the settings | the window follows and the shell saves it |
| Backup saved | name with today's date, `.json` added, mode 0600, title, path and file name not in the log |
| Backup with one unknown book restored | 4 books unchanged, 1 waits for its PDF |
| A PDF worker of an older build (protocol 1) put beside the app | "could not be read because a part of Lectrice is missing. Reinstall Lectrice.", at once |
| The AppImage | starts and opens a file given by its full path; a relative name is left out |

Packages of this state were built with both scripts: rpm, deb and AppImage carry the app, the worker and the entries as
planned; the Windows installer carries both programs and compiles with our hooks.

**On a Windows PC, besides what is listed above:**
- "Open with" for a PDF shows Lectrice, once and not twice; the default PDF app is the same before and after installing.
- Ten selected PDFs opened with Lectrice, with the app closed and open: all arrive, one Lectrice runs.
- A name with `ü`, a space and `%`; a PDF on a network share.
- After uninstalling, no `Lectrice.pdf` and no `Applications\lectrice.exe` under `HKCU\Software\Classes`.
- `powercfg /requests` while a book plays, after Pause, and with the switch off.
- "See page", and a backup saved and restored.

**Needs a security review** (user rule): files from outside, page pictures, backup.
