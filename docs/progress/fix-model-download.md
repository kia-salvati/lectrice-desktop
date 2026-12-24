# The voice-model download that ends with an error (2026-12-20)

Branch `fix/model-download`, here, in the main repo (the page) and in `lectrice-android`. The user's report: in desktop
0.2.0, on Windows and Linux, the download always ends with an error when it completes. No error text, model name or log
came with it.

## What was tried on the released 0.2.0 (Linux, through its own window)

A local server plays GitHub; the unchanged program is sent to it with `HTTPS_PROXY` and `SSL_CERT_FILE`.

| Case | Result |
|---|---|
| Fast, Small, Full quality, first run (RPM) | installed, engine ready |
| Fast from the real GitHub (HTTP/2, RPM) | installed, engine ready |
| Fast, AppImage | installed, engine ready |
| Full quality in use, Fast from Settings, "Use this" | switched |
| paused, resumed, killed (while downloading, and while unpacking), started again, resumed | installed |
| a book open while the download completes, then Play | reads |
| cut at 50 %, cut at the last byte, reset after the last byte, no Range, no or too large Content-Length, chunked | installed |
| the server's file too short | "The download failed", and every retry too (416, the partial file is kept) |
| HTTP 500 | shown as "No internet connection" |
| **the unpacked folder or the finished archive held by another program for 3 s** | **"The download failed. Try again in a moment." right after "Unpacking…"** |

**The report was not reproduced on Linux without holding files.** With held files, the released program gives the
reported symptom: an error exactly when the download completes.

## The fault

After the checksum, the installer renamed the folder it had just written and deleted the archive it had just read, each
tried once. Windows refuses both while another program has one of the files open, and a virus scanner opens files that
were just written. Two things made it worse:
- a failed delete of the archive counted as a failed install, although the model was already installed, and its engine
  was never loaded;
- every such failure was shown as "The download failed".

That this is what happened on the Windows PC it was reported from is likely but not proven: it needs the log from that PC (the line
"Model install failed"). It doesn't explain a failure on Linux.

## What changed

- `fs_util::retry_while_in_use` with `platform::is_file_in_use`: moves and deletes wait for another program, up to 30 s
  for an install, 3 s for leftovers and small JSON files.
- Once `installed.json` is written the bundle is installed. Leftovers are only logged and removed at the next start; one
  that can't be removed no longer stops the app from starting.
- When the swap with an older copy fails, the older copy goes back.
- A server file that ends early goes on while it grows; an attempt that brings nothing new counts as a damaged copy, and
  the file is fetched again from the start.
- "Try now" or Resume pressed just as a wait began could be lost for the whole wait; fixed.
- The log records every wait for held files (action, OS error code, how long), also one that ended well, and a failed
  install with its step and OS error code. The home folder is written as `~`.
- `failed` carries `step` and `waitingForNetwork` carries `reason`; the page names both (contract updated). Layouts are
  unchanged.

## Android

The fault above isn't there: the result of deleting the archive is ignored, and other programs can't open files in the
app's private storage. Its chain had faults of its own around the same moment, fixed on the same branch:
- an unexpected error after the last byte (reading the archive, writing the marker) wasn't caught and would have closed
  the app; it is now shown;
- the final "damaged" message said "Retrying…" although nothing was, and a storage error said "Check your connection";
  an install failure now says that the download is complete;
- the wait between two tries (30 s to 5 min) looked like a stuck download; it now has a banner;
- a connection that ended early without an error threw away everything downloaded; it now resumes;
- a 416 answer kept the bad partial file, so every retry failed; it is now fetched again.

Debug builds can take the archives from a test server on the phone's own 127.0.0.1 (`app/src/debug/`). Release builds
compile `app/src/release/…/ModelConnection.kt` instead, which has no such switch.

## Tests

`models/installer/tests/over_http.rs` goes through the real HTTP client, a redirect and a local server. On the 0.2.0
code 4 of its 6 tests fail (archive held, folder held, leftover at start, file too short); on this branch all pass.
Through the window of the test AppImage: the two held-file cases install, a file held for longer than 30 s gives "The
download is complete, but installing it failed…", and "Try again" then installs without a second download.

Android: `ModelDownloadOverHttpTest` takes the real Fast archive through real HTTP, a redirect, a cut and the checksum;
`the_released_archives_unpack_to_their_kept_files` unpacks all three with the app's own unpacker. Both run only with
`LECTRICE_MODEL_ARCHIVES=<folder with the archives>`.

## Not proven

- A Windows installer was cross-built for the user's own test (local, not a release); its log decides the question.
- Nothing here ran on Windows; the Windows code is only type-checked (`cargo xwin clippy`). The error codes (5, 32, 33,
  145) are from the documentation. Wine isn't installed, and it wouldn't show a virus scanner's locks either.
- The cause of the failure on the user's Linux machine.
- On a phone: nothing ran there, so the engine load and the screens after a download are untested on the device.
