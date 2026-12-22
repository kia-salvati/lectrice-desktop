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

To add "awake while listening": an `AwakeReason::Listening` and a caller that knows when the page plays. Ports and
adapters stay as they are.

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

fmt; clippy `-D warnings` for Linux and for the Windows target; `cargo test --workspace`. One test of the phone helper
(`a_paired_phone_that_floods_and_never_reads_…`) is close to its own 10 s limit (8.6–9.1 s alone, 6 of 6 passed) and
failed once in a full run on the busy machine; nothing here touches it.

`page_source` of the core is `None` here: page pictures (feature 7) aren't wired on the desktop yet.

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
