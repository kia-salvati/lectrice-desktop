# A voice download that stops at 100 %, and an app that vanishes after it (2026-12-20)

Follows `fix-model-download.md` (held files, short files). A tester found two more conditions on the released 0.2.0. Both
were played again before anything was changed, with a local server in GitHub's place and the real window on a virtual
screen.

## 1. "No internet connection" at 100 %

| Server | 0.2.0 | now |
|---|---|---|
| sends every byte without a length, then keeps the connection open | bar at 100 %, after 30 s "No internet connection. … Trying again in 30 s", installed after 61 s | installed, no wait, no message |
| the last 100 KB hang once | the same message, installed after about a minute | 10 s of silence, "The connection got stuck.", 1 s wait, the rest over a new connection |
| the last 100 KB hang on every try | waits of 30, 60, 120 s … without an end (the tester's run) | 8 tries in about 3 minutes, then "The download stopped: …" with "Try again"; the bytes are kept |

**The first row fits the user's report: an error every time, at the moment the download completes.** The downloader waited
for the connection to end although it had every byte. HTTP/1.1 with a `Content-Length` hides this (the HTTP client stops
by itself); a proxy or VPN that drops the length does not, and HTTP/2 ends a file with a flag of its own. Whether the
user's network does this is not known; the log now says so (below).

What changed:
- At the size the manifest pins, the download is complete: the connection is dropped and the checksum decides. Bytes
  after that size are ignored.
- A connection that is silent for 10 s (was 30 s) is given up. Every request has a connection of its own.
- Waits of 1, 2, 4, 8, 16, 30, 30 s (was 30 s to 5 min). Eight tries in a row without a new byte end the download
  (`failed`, `step: connection`), also for 5xx answers; a new byte or "Try now" starts the count again.
- The page names what is known: can't be reached, got stuck, was lost, or the server has a problem. It never mentions the
  internet. Percentages are rounded down, so 100 % means that nothing is missing; checking and unpacking have no
  percentage and their own words, also in the library's strip.

## 2. The app vanished while the voice loaded

Both endings exist, and neither leaves a line in the log:
- **Killed by Linux** when the memory limit is reached (`oom_kill 1`, played on 0.2.0 with 250 MB of room).
- **An abort inside the app** when an allocation fails instead: onnxruntime throws `std::bad_alloc`, and Rust can't catch
  it ("Rust cannot catch foreign exceptions, aborting"). Played with a limit on the address space. Windows refuses
  allocations in the same way, so there this is the likely ending.

Measured (8 threads, anonymous memory):

| Model | loaded | peak while speaking a 10 s sentence |
|---|---|---|
| Fast | 245 MB | 474 MB |
| Small | 245 MB | 486 MB |
| Full quality | about 400 MB | 637 MB |

0.2.0 already let the old engine go before it loaded the new one, so two engines are not in memory together; the app
keeps about 220 MB of the old one's memory and uses it for the next.

What changed:
- Before a load the app asks how much memory is left (Linux: available + free swap, or the tightest cgroup limit;
  Windows: what it still promises to a process) and needs 650 MB, or 850 MB for Full quality. Too little is a message with
  both numbers and "Try again" instead of a load. Unknown memory counts as enough.
- A switch is refused before the voice in use is touched, so playback and exports go on. After any other failure the old
  engine is loaded again. The card of the model that was asked for says what happened.
- The chosen model is saved after its engine has loaded, so an app that ended during a switch starts with the model that
  worked. Every load leaves a mark in `prefs.json` until it is over; the next start logs a mark it finds, and after two in
  a row it starts without the voice and offers "Try again", so a load can't keep the app from opening.

## 3. The log

For every connection: HTTP status, announced length, protocol, offset, bytes received and expected, how it ended
(`complete`, `closed early`, `failed` with `Unreachable`, `Stalled` or `Cut`), the OS error code and the time. Then the
checksum, unpacking, the install, the memory before the engine, the engine's load, and at the next start a load that
ended the app. No addresses and no URLs.

How to read the user's case: `Stalled` with `bytes_done` just below `bytes_expected` = the first report's condition; a log
that ends at "Memory before the speech engine" = the second.

## Android

- The same rules for the download (complete at the known size, 10 s, 8 tries, the same waits); the tester saw it retry
  without an end. A download that hung while the user paused could later show "tries again" over "Paused", and a resumed
  one could write the same file beside it; both are fixed.
- The core already lets the old engine go first. Now the phone's free memory is checked before a load (490 MB, Full
  quality 640 MB), and a refusal keeps the loaded engine and says to close other apps or pick a smaller model.

## Checked

- Suites, clippy `-D warnings` and fmt. On a copy without the fixes, 8 of the new or changed tests fail.
- Linux, real window, temporary data: every row of the table above, a restart with 100 KB missing ("Paused · almost
  140 MB of 140 MB", then "Resume"), a first run with 250 MB of room (message; "Try again" works once there is memory), a
  switch with 100 MB of room (refused, the old voice stays in use; "Try again" works afterwards).
- Android: unit tests, and the real Fast archive over real HTTP with a tail that hangs and a connection that stays open.

## Not proven

- Nothing ran on Windows: the memory call and the messages there are only type-checked.
- A refused switch was not tried while a book plays or exports.
- Nothing ran on a phone. The memory numbers were measured on the desktop.
- HTTP/2 was not played; the test servers speak HTTP/1.1.
- **An allocation that fails while a sentence is spoken still aborts the app.** The check makes it unlikely, not
  impossible. Only a C++ wrapper around sherpa-onnx that catches its exceptions would end it; that belongs in the core.
