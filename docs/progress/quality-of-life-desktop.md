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
