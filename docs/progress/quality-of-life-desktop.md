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
| Command `take_opened_files()` | Answers `{ files: [{ token: string, name: string, sizeBytes: number }], leftOut: number }`, the files in the order they came. **Each file is handed out once**: it must go into the queue or be given back. `leftOut`: files the shell had no room for since the last answer; the page tells about them, also when `files` is empty. |
| Command `drop_opened_files({ tokens: string[] })` | Gives files back that won't be imported: over the page's limit, or cancelled before their turn. Until then they count. Unknown tokens are fine. |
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
- **How many:** the page keeps its limit of 50 and its "left out" text. The shell keeps up to 1,000 files, waiting and with the page together, and says how
  many it left out.
- **A page that starts anew** (a reload, or its process died) gets the files again that the old one had not begun to import.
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
- The AppImage's own entry names no PDF type for the same reason. A relative name works with the AppImage since
  round 13 (its start script changes the folder, its runtime tells the old one).
- Windows: `src-tauri/windows/installer-hooks.nsh` instead of Tauri's `fileAssociations`; only our own keys and one value
  under `.pdf\OpenWithProgids`, removed by the uninstaller.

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

# After the review (2026-12-23)

The page's part is in the main repo, `docs/progress/quality-of-life-page.md`.

**One Lectrice per library** (`library_owner.rs`). The way the plugin finds a running app has gaps on Windows (read in its code): between its mutex and its
window a second start goes on as a second app; it waits 10 s for the first app's main thread, which loads the voice model, and then ends with its files; and an
app that is quitting still takes files.
- The first start locks `library.lock` in the data folder until its process ends. The system lets go of the lock, also after a crash.
- A later start writes what it was opened with into `opened/` beside the lock and waits until the app has taken it. The app looks there every 0.3 s on a thread
  of its own, so a voice model being loaded doesn't matter. It stops taking first thing when it quits; then the later start gets the lock and becomes the app.
- After 90 s without either, the start says so in a dialog and takes its files back. A drive without locks: the app starts and the log says it.
- The plugin only brings the window to the front now. Both systems use the same code, so the tests on Linux count for Windows as far as files and locks go.
- A file name that isn't valid text now works at later starts, too.

**A desktop that hangs** (`bounded_worker.rs`, `linux/desktop_bus.rs`). Connecting to the bus had no time limit, and three services that hang took 5 s each.
- All calls for holds and notices run on one thread: 2 s for each step, 5 s for the whole request, refused at once while an earlier one hangs.
- Quitting waits for none of them. The hold ends with the connection, and that with the process. If the desktop hangs on the way out, the process ends 3 s later.
- The phone helper asks on a thread of its own, so a phone's sentence and the status don't wait either.
- A refused notice closes its connection, which ends the thread that listens for presses. Before, each left one.

**A press on a notice counts only from the program that showed it.** The bus writes on each message who sent it, and never gives that name away again. So
the numbers of a service that was started again aren't taken for ours either. Nothing else depends on a press than the window coming to the front.

**A file that can't be written leaves nothing behind.** `write_private_file` deletes its temporary file after any failure. It serves the backup, all settings, the
paired phones and the key. Looked at too and fine: "Save as…" of an export deletes its copy; a model that can't be unpacked is removed; a model's partial
download stays on purpose, to go on later. Quitting waits up to 10 s for a backup that is being written, and begins no new one.

**Files from outside are counted right:** see the contract above.

**Small ones**
- The opened backup is let go when the page starts anew.
- The app asks the PDF worker for its version before the first job, and again when the file has changed. Another build's is refused with "Reinstall Lectrice.",
  also when it speaks the same protocol. Two builds of the same version can't be told apart. The core's question how much memory is free for cleaning goes on
  to the program's own answer.
- Windows: device names in any folder (`COM1`, `NUL`) are refused, and the real path is looked at, not only the given one.
- One list of hidden characters: the core's, for names of computers, notices and files. Two characters XML can't hold no longer cost a notice on Windows.

**Left as it is**
- A notice shows the book's title, also on a lock screen that shows notices (spec). Some desktops may make a link of an address in a title.
- Any program of the same user can hand files to Lectrice.
- Two data folders on one session bus (only by setting `XDG_DATA_HOME`): the second start ends and its files aren't opened.
- Lectrice doesn't start on a session bus that takes the connection and says nothing: the single-instance plugin waits there without a limit, as before.

**Run in the real window** (release build of this branch, core `34877d2`; own data folder, session bus, virtual display, no sound device, pretend services and
power supply, invented PDFs)

| Checked | Result |
|---|---|
| Ten starts at one moment, app closed | one Lectrice, all ten books in after 2.6 s; the nine others had handed over before the voice model was loaded |
| Started with a file right after the window was closed | the new start waited, became the app and opened the book |
| 1,100 files, then 1,000 more | the page says that 1,050 were left out; the 1,000 are all taken again |
| Export done, another window in front, then the signal of a press from another program, with ten numbers | ignored; the service's own press counted |
| Services frozen before the export began | the system's own service held off sleep, the export went on, no more threads |
| Quit during an export: services frozen while holding / before / the bus itself frozen | 1.1 s / 2.2 s / 4.6 s |
| Backup saved three times to a full drive | told each time, nothing left on it, no name in the log |

**One target folder for several worktrees:** the local `.cargo/config.toml` gives the crates of this worktree a `codegen-units` of their own, so that two worktrees
don't write the same files (see the core's note).

# With the core of round 12 (2026-12-23)

**The new fields and functions of the core needed no change in the shell.** It compiles and does the right thing as it is; two gaps got tests:
- `BackupSettings` goes through as the page sends it, so "Keep the computer awake" and "Keys with one letter" are in the file and come back, also when they are off.
- `ExportRecord.text`: the watch on the export records passes them on whole. The shell makes no `NewExport` itself.
- `DocumentMeta.failed_update`: the reasons come from the desktop's own PDF reader. A PDF that can't be read counts, so `isOutdated` is false after the first try. A missing or foreign
  PDF worker is `PdfReaderMissing`, which doesn't count.
- `DamagedBook`: `/api/documents/damaged` is one more route of the core's router. No adapter of ours stands in between.

**Drop-down lists opened white in the dark theme, only in the AppImage.** Its start script (Tauri's `linuxdeploy-plugin-gtk`) sets `GTK_THEME` to `Adwaita:light` or `:dark`, by the system. GTK then ignores
what the window asks for, and WebKitGTK lets GTK draw the open list. Shown with the round-12 state: the same app with and without that variable, and started by the AppImage's own script.
- `composition/gtk_look.rs` lays the same theme in the window's colours over it, only where `GTK_THEME` is set. It has to be above the priority of the *settings*: that is where GTK puts its theme,
  not at the one it calls "theme" (tried).
- Same cause, so mended with it: whatever else GTK draws there, as the title bar on GNOME, and Light picked on a dark system. Looked at: only the lists.
- Windows draws the lists in the web view, by the page's `color-scheme`. Not seen on a Windows PC.

**Run in the real window** (release build, core and page of `lectrice-core-features`; own data folder, session bus, virtual display, silent sink, invented PDFs)

| Checked | Result |
|---|---|
| The list of speeds: Dark at the start, Light picked while it runs, Light under `Adwaita:dark` | dark, white, white |
| A cut `meta.json` | the library names the book; its PDF opened from outside repairs it, place and bookmark are back, the line is gone, also with the library on the screen |
| A book of cleaner 9 whose PDF copy is broken | opens as saved; `isOutdated` true the first time, false after a restart |
| Backup with both switches off, both turned on, restored | both off again; file 0600 |
| Whole-book export | the ⋯ panel shows all of it with the ways out; the record says `"text":{"cleanerVersion":17}` |
| "Back" after a jump | returns, then offers nothing; the next jump offers it again |
| Search field in 840 pages | 37 to 89 ms from the key to the picture |

Gates: 317 tests (3 ignored), clippy `-D warnings` for Linux and Windows, fmt. `cargo -v` names the six core crates from `lectrice-core-features`.
**`DOCS_RS=1`, which the Windows clippy needs, must not reach a Linux build:** `sherpa-onnx-sys` then links nothing. The next build without it puts that right.

# After test round 13 (2026-12-23)

**D13-1, dialogs that open in the app's own folder.** A dialog that isn't told a folder opens in the process's own one; for the AppImage that is its read-only content. We told it Documents or Music
only when the system *names* them, and the tester's sandbox has no `user-dirs.dirs`. Shown with the tested AppImage:

| The user's folders | Before | Now |
|---|---|---|
| Not named by the system | `/tmp/.mount_…/usr` | home |
| Named, but not there | home | home |
| Named and there (this laptop, a usual Fedora or Ubuntu) | Documents | Documents, or the last one used |

- `dialog_folders.rs` (infra) keeps the last folder for backups, audiobooks and voice models in `dialogs.json` (0600): only after something was saved or opened there, and it is used only while it is there. Else
  Documents; Music, then Documents; Downloads; and home at the end. All five dialogs of the shell come from `commands/dialogs.rs`. The folder is neither told to the page nor logged.
- "Import a voice model" had no folder at all; it is fixed with the others.
- "Open PDF…" is the web view's own dialog. It opens at "Recent", in the AppImage, too. Nothing to mend.
- **What else hangs on the working folder:** file names without a folder on the command line. They were left out in silence; now `OWD`, which the AppImage's runtime sets, says where they are meant from. It counts only when
  the program really lies in that AppImage. The folder itself must stay as it is: the web view finds its own programs by it.

**D13-2, several removed books.** `BookRemoval` deleted the first book when a second one was removed; a test shows it. Now all removed books wait together for `book_purge`, each with its own answer about its audiobooks.

**D13-3, books that wait for their PDF.** New command `backup_waiting()` → a number, the core's own count.

**Run in the real window** (AppImage of this branch, own data folder, virtual display, silent sink, invented PDFs): the five dialogs with and without named folders; a backup and an audiobook saved elsewhere, and the next
dialog opens there, also after a restart; the AppImage started in a folder with `small-quay.pdf`; two books removed, "Undo all", removed again and gone after 8 s; a cut copy of a PDF, repaired by adding it; a
backup restored into the empty library, and the line about the waiting book, also after a restart. No folder, title or file name in the log.

Gates: 325 tests (3 ignored), clippy `-D warnings` for Linux and Windows, fmt.

**On a Windows PC:** save a backup to another folder and press "Save a backup…" again: the dialog opens there. Delete that folder and press it again: it opens in Documents.

## Waiting books can be forgotten (2026-12-23)
New command `backup_forget_waiting()` → how many they were; the core deletes places, bookmarks and names for good, and the next backup no longer passes them on (test). The page asks before it.

## The AppImage's own start program is pinned (2026-12-23)
Every AppImage starts with a small program that is not ours (AppImage's `type2-runtime`). The packer fetched it from GitHub at each build and nobody checked it. Now `build-release.sh` keeps a copy with a SHA-256
like the other tools, hands it to the packer (`LDAI_RUNTIME_FILE`), and compares the start of the finished AppImage with it. Either one that differs ends the build.
- **Where the copy is from:** our own AppImages. v0.2.0 (14 November) and test rounds 11 to 13 start with the same 944,632 bytes, but for the 16 of the packer's checksum. They name commit `fedfad5` of the project.
- **How sure that is:** it is what GitHub gave us over HTTPS on several days, not once something else. It was not compared with a digest from GitHub or built from its source. Do that at the next update.
- The address is a moving one ("continuous"): on a computer without the copy a newer file fails the check, as with `linuxdeploy-plugin-appimage`.

# After test round 14 (2026-12-23)
The causes and rules for the place, the full disk, the sound output and the cards are in the main repo, `docs/progress/quality-of-life-page.md` and `-core.md`.

**D14-6, the window froze when the process that draws it died.** That is WebKitGTK's own process (`WebKitWebProcess`); ours goes on. Tauri tells of it on macOS only, but it hands out the web view, and WebKitGTK has a signal for it
(`web-process-terminated`). `page_recovery.rs` loads the page again: its address names the book, and the place is saved at every sentence. Playback is paused then.
- Three times in a row; after that a dialog says what happened and to start Lectrice again. A page that dies again and again would only keep the computer busy. The count starts anew only when a page has lived for five minutes: a book that needs
  more memory than there is can take half a minute to die, each time (first it was three times within a minute, which such a page never reached).
- A start of the page already ends the hold on sleep and lets go of an opened backup and files. Nothing else in the shell belongs to a page.
- `webkit2gtk` (MIT) became a direct dependency at the version Tauri uses; nothing was downloaded.
- **Windows: nothing changed.** WebView2 shows a page of its own then, which offers to load ours again (from its documentation, not seen).

**Run in the real window** (debug build with this core and page; own data folder, session bus, virtual display, silent sink, invented PDFs; "before" is the AppImage of round 14)

| Checked | Before | Now |
|---|---|---|
| 25 s of sentences of about a second | sentence 25 plays, 1 is saved | the same sentence, one write for each |
| `kill -9`, and the window's close button, in the middle of it | | the sentence that played |
| Library on a full drive of 8 MB, a book opened from the list | "This book could not be opened" | opens; the first place that is refused is named; after making room it is saved |
| Sound server ended while a book plays | "Couldn't make audio for this sentence" | the sound output is named; Play goes on |
| "Audiobook ready" on screen, two files opened, one bad | message hidden (test report) | "1 of 2 PDFs could not be opened", then "Audiobook ready" again |
| `WebKitWebProcess` killed while a book plays | frozen (test report) | the book is back at the sentence that played, paused; killed again and again, the dialog |

Gates: 327 tests (3 ignored), clippy `-D warnings` for Linux and Windows, fmt.

**The AppImage's packer comes out of the checked `linuxdeploy` (2026-12-24).** Tried without network, with the programs of round 14: Tauri called the script that stands for the packer, and the AppImage holds the same files, byte for byte, as the one the separate packer
made (but for the new license notices), and starts with the checked runtime. That AppImage was not started. Tauri's tools are in a folder of their own for each build now, so `~/.cache/tauri` stays as it is.

# The reader's buttons and notes (2026-12-24)
How it looks and works is in the main repo, `docs/progress/quality-of-life-page.md` (N2 to N6). The shell passes the bookmarks' new routes through; one thing is its own.

**Closing the window while a note is being written.** The app ends without telling the page, so up to two seconds of typing were lost. `window_close.rs`: the page says when the card of a note is open (`note_open`); then, and only then, a
close request first asks it (`window-closing`) and waits up to 2 s for `window_close_answer`. The question about exports and phones comes after it.
- The wait is on a thread of its own, because the page's answer needs the main one. A second press of the close button takes over from the first.
- "No" keeps the window open: the note could not be saved, and its card says why. The page says it only once for the same text, so the next press closes the window.
- A page that doesn't answer doesn't hold the window. A new page has no note open.

**Run in the real window** (debug build with this core and page; own data folder, session bus, virtual display, silent sink, invented PDFs)

| Checked | Result |
|---|---|
| Close request right after the last letter | closed after 0.4 s (0.3 s without a card), the note is whole |
| "Reload" and "Back" of the web view's own menu 0.6 s after the last letter | the note is whole; the book is open again at its sentence, or the library is there |
| The book's folder can't be written to | the window stays, the card says "The note was not saved. Try again."; the second request closes it |
| A book plays, B twice, a note, Ctrl + Enter | it waits and goes on |
| A note while an export runs | the export goes on and is done |
| Typing a note in 840 pages, with the core, from key to screen | 43 to 68 ms, while a compiler ran beside it |
| "Find" for a word of a note | "In your notes · 1" |
| Words of the notes in the log | none |

Gates: 331 tests (3 ignored), clippy `-D warnings` for Linux and Windows, fmt. **On Windows none of this was seen;** the checks 17 to 19 below are for that.

# Test builds of round 15, the release candidate (2026-12-24)
Desktop 0.3.0 with core and page 0.5.0 (core at `b1e15f5`), all from this worktree and `lectrice-core-features`: AppImage, deb, rpm, Windows installer.

**The Windows installer without network.** Tauri fetches `nsis_tauri_utils.dll` at every build on Linux (it looks for `NSIS.exe`, which only its Windows tools have) and deletes its tool folder before. In the test rounds before, `makensis`
was called by hand on a script that Tauri had written in round 12. That script would have been wrong now: the old version number and size, and without `licenses/adobe-glyph-list.txt`, which came later. Now Tauri writes it and calls `makensis`:
1. `scripts/build-windows.sh --no-bundle`
2. `cargo tauri bundle --target x86_64-pc-windows-msvc --config src-tauri/tauri.worker.conf.json`, with `target/nsis-bin` first in `PATH`, `XDG_CACHE_HOME` on an empty folder (so `~/.cache/tauri` stays as it is), and
   `TAURI_BUNDLER_TOOLS_GITHUB_MIRROR_TEMPLATE='http://127.0.0.1:8099/<asset>'`, where a small file server gives out the cached DLL. Tauri checks its SHA-1 as always.

**Over an installed 0.2.0** (read in the script, not run): the version is higher now, so the installer has a new page. "Uninstall before installing" is chosen at first; "Do not uninstall" is what we want. Both keep books and voices, unless
"Delete the application data" is ticked in the uninstaller. A running Lectrice is ended after a question. Every file of 0.2.0 has its place in 0.3.0, so nothing is left over; the "Open with" entries are written again each time.

**Found in the smoke test: the window freezes on Linux when a book is left within about a second of its opening.** Not new, the AppImage of round 14 does it, too. Fixed, see the next part.
- Two of two times with the 1,032-page book and another book opened from outside at once; not after 1.5 s (8 times) or 4 s (5 times), and not in 168 quick jumps in a book.
- The cause, from the stack of the frozen `WebKitWebProcess`: `useAudioElement` lets go of its element (`removeAttribute('src')`, `load()`) while WebKitGTK still opens the clip. The main thread takes GStreamer's pipeline down and waits for
  a lock that the `wavparse` thread has, and that one waits for the main thread. The process doesn't end, so `page_recovery.rs` hears nothing.
- Windows has another engine; there it was not looked at.

# The frozen window (2026-12-24, after test round 15)
**The cause** is in WebKitGTK and was shown there without Lectrice: a clip that is taken away *or replaced* while it is being opened can lock the page's process for good. The numbers, the page's new rule (a clip is changed only when it is
open) and what depends on it are in the main repo, `docs/progress/quality-of-life-page.md`.

**Run in the real window**, with the 1,032-page book, the same script for both, and other programs keeping the computer busy. Each of the 11 freezes had the known two stacks. The 10 gave no answer for 17 s; one from a try before had the same stacks.

| | AppImage of round 15 | Now |
|---|---|---|
| 200 times: open the book, leave it 0 to 3 s after it is there | froze 10 times | 0 |
| 300 steps, jumps in text and chapters, each after 10 to 500 ms, with changes of speed and voice meanwhile | froze 11 times | 0, and it played at every one of 15 looks |
| Memory of the page after the 200 / the 300 | 399 / 503 MB | 447 / 596 MB |
| 20 times: open the book, close the window 0 to 3 s later | its process is gone after at most 6.9 s | 6.7 s |
| Media keys and the system's media display, 15 steps | | the same answers |
| Sound server stands still for 15 s while a book plays | the page stands still with it, and can be used again when it is back | the same |
| Listening for 15 minutes, both at the same time, 145 sentences each | from the end of a clip to the start of the next one 280 ms in the middle, 95 % under 470 ms | 240 ms, 95 % under 400 ms, longest 500 ms, every sentence whole |
| Memory of the page before and after the 15 minutes | 448 → 471 MB | 450 → 471 MB |

**A page that hangs is loaded again, too** (`page_recovery.rs`). Until now only a process that *ended* was noticed, and one that waits for itself doesn't end. WebKitGTK tells when its page has not answered a key, a wheel or the mouse for
3 seconds (`is-web-process-responsive`), and again when it is back. If it isn't back 30 s later, its process is ended, and what is there for a dead one does the rest: the book is back at its sentence, paused, three times at most.
- **False alarms:** the largest books keep the page busy for two seconds. Tried: stopped for 24 s, the page went on and had lost none of twelve key presses. A computer that sleeps doesn't count, its clock stands still.
- Stopped for good: back after 33 s, two times in a row. A page that is hung and that nobody touches isn't noticed; it is with the first key or movement of the mouse.
- What it can cost: up to two seconds of typing in a note, and a PDF that was dropped on the window and is still being read. `webkit2gtk` has its feature `v2_34` switched on for it, which Tauri does anyway.

**Closing the window during a very fast burst of typing loses its last letters** (12 ms a letter). Left as it is: WebKitGTK hands the page one key at a time, and the shell's question goes past those that wait. A fixed wait in the page would not
be enough for a long burst, and waiting until the typing has come to rest is more than a line. At human speed nothing waits.

**Not seen:** Windows (another engine; the page's rule is the same there and was tried in Chrome), and a real desktop with real sound.

Gates: 331 tests (3 ignored), clippy `-D warnings` for Linux and Windows, fmt.

## Test builds of round 16, the release candidate (2026-12-24)
AppImage, deb, rpm and Windows installer from this worktree and `lectrice-core-features` (core at `7992e33`), made as in round 15 and without network. The app and the PDF worker in the AppImage are the same, byte for byte, as in the one of
the runs above, which was built before the last commits (documents and a test).
- **Smoke test of the AppImage:** the 1,032-page book opens in an empty library (18.6 s) and plays; a note is written, saved, found, and still there after a restart; "About" says 0.3.0; an export of 242 s of sound is done after 67 s; nothing of
  the note in the log.
- The large book and at once a small one opened from outside, 13 times: no freeze. Round 15 froze three of three times.
- Another 15 minutes of listening, while other builds ran on the computer: 141 sentences, every one whole, at most 710 ms between two.
- **The Windows installer** has the same 54 files as that of round 15; only the app and the PDF worker are others. It was not run.

## The first run of the workflow (2026-12-25)
It built everything and ended without a word in "Check the packages". Ubuntu 22.04's `rpm2cpio` (4.17) unpacks all 53 files of a Tauri `.rpm`, but ends with 1, because Tauri doesn't note the size of the content in it; Fedora's ends
with 0. Shown in the same container with the `.rpm` of round 16. `check-linux-packages.sh` compares the unpacked files with the checksums in the `.rpm` now, which says more than that answer did.
`build-windows.sh` builds with `--locked`, like the Linux script.

**The second run** built and checked the files, and all six systems refused the AppImage. On Fedora the page's process crashed: no `libGLESv2.so.2`. On Ubuntu and Debian Lectrice ended at once: no CA certificates. Both are missing in bare
containers only (`docs/linux-release.md`), so the test installs them now. Shown here with the same files in the same containers.

**Found with the files of that run on a laptop:** the AppImage said that ffmpeg doesn't run. The test builds made on Fedora 44 didn't have this, because their libraries were the laptop's own. Links ("Newer versions on GitHub") go through `xdg-open` and
`gio`, and the question about the firewall through `firewall-cmd`; both had the same illness. The cause and the cure are in `docs/linux-release.md`. The workflow asks for a working ffmpeg on all six systems now; with the old AppImage that
fails on Fedora 44, with the new one it passes.

## Checks on a real Windows PC

Please go through these in order. For each one: what to do, and what should happen.

**Opening files**
1. Lectrice is closed. Select ten PDFs, right-click, "Open with", Lectrice. *One* Lectrice window opens and all ten books come in.
   Look in the Task Manager: "Lectrice" is there once.
2. The same again while Lectrice is open.
3. Close Lectrice and, right after that, double-click a PDF. After a moment Lectrice opens with this book.
4. In the settings choose the "Full quality" voice and close Lectrice. Start it, and at once open two PDFs with it. Both come in.
5. Open 60 PDFs at once. Lectrice adds 50 and says how many it left out. Then open one more: it comes in.
6. Open a PDF with `ü`, a space and `%` in its name, and one from a network drive.
7. "Open with" shows Lectrice only once, and your normal PDF program is still the normal one.

**While it works**
8. Open the Terminal as administrator. Play a book and type `powercfg /requests`. Lectrice is listed under SYSTEM. Press Pause, wait 10 seconds, type it
   again: Lectrice is gone.
9. The same during an export. Then end Lectrice in the Task Manager and type it again: Lectrice is gone.
10. Start an export of a short book and click on another window. A notice comes when it is ready. Its button brings Lectrice to the front.
11. Search for a short word in the longest book you have. The page stays quick.

**Backup and update**
12. Save a backup to a USB stick that is full. Lectrice says that the disk is full, and there is no file `.lectrice-…` on the stick.
13. Save a backup to a normal folder and restore it.
14. Install the new version while Lectrice reads a large PDF. Afterwards PDFs still open. If it says "Reinstall Lectrice", install once more and tell me.
15. Uninstall. Lectrice is gone from "Open with".

**Colours**
16. Settings, Reading, Theme: Dark. Open a book, press ⋯ and open the lists for speed and voice: they are dark. The same with Light while Windows is dark: they are light.

**In a book**
17. Open a book. "Library" stands at the top left and a gear at the top right, also while it plays and scrolls. Press both.
18. While a sentence is read, press the small sign at its right: it is filled. Press it again: a card opens. Write a note and close the Lectrice window at once, without "Done". Start Lectrice again: the whole note is there.
19. Write in a note, right-click beside the card and choose "Reload" ("Refresh"). The note is there afterwards. The same with "Back".
20. Open your longest book and press "Library" at once, ten times. Then play it and hold the right arrow key for a few seconds. The window answers all the time, nothing is heard after "Library", and the sentences follow each other without a break.
