# Windows test checklist (W3, 2026-10-25)

For the first Lectrice installer built for Windows. Tick each line, note anything odd, and send back what the end of
this page asks for. Nothing here needs admin rights.

## 0. Copy the files over

On the laptop, everything is in one folder:
`~/Desktop/learning/lectrice-desktop/target/x86_64-pc-windows-msvc/release-for-windows/`

- `Lectrice_…_x64-setup.exe`: the installer
- `lighthouse-test.pdf`: a short made-up book (two chapters) for the tests
- `SHA256SUMS`: the installer's checksum
- this checklist

Copy the folder to the Windows PC with RustDesk's file transfer (or a USB stick), for example into `Downloads`.
Optional check in PowerShell: `Get-FileHash .\Lectrice_*-setup.exe` must match the number in `SHA256SUMS`.

## 1. Install

- [ ] If the first (broken) installer was run: delete its **Lectrice** shortcut from the desktop (it points to a file
      that was never installed). It installed nothing else, so there is nothing to uninstall.
- [ ] Double-click the installer. Windows shows "Windows protected your PC" (the app isn't signed yet): click
      **More info**, then **Run anyway**.
- [ ] It installs without asking for an admin password.
- [ ] Before closing the wizard, click **Show details**: the list shows lines like `Extract: lectrice.exe`, not just
      "Completed".
- [ ] The app is in `%LOCALAPPDATA%\Lectrice` (paste it into Explorer's address bar; for example
      `C:\Users\<you>\AppData\Local\Lectrice`), with `lectrice.exe`, `uninstall.exe`, `native\pdfium.dll`,
      `native\ffmpeg.exe` and a `licenses` folder.
- [ ] Settings → Apps → Installed apps lists **Lectrice** (that's where to uninstall it later).
- [ ] **Lectrice** is in the Start menu and starts from there.

## 2. First run: the voice model

- [ ] The window asks you to pick a voice model. Pick **Smaller** (quicker to download).
- [ ] While it downloads, press **Pause**, wait a few seconds, then **Resume**: it goes on from where it was.
- [ ] When it's done, the library screen shows up.

## 3. Read a PDF

- [ ] Open `lighthouse-test.pdf` with the open button.
- [ ] Go back to the library and open it again by dragging the file onto the window.
- [ ] Press play: you hear the voice and the current sentence is highlighted.
- [ ] Open the chapters panel and jump to Chapter 2.
- [ ] Set the speed to **1.5×**: faster, but the voice doesn't sound higher.
- [ ] Change the voice.
- [ ] Close Lectrice and open it again: the book is in "recent" and continues where you stopped.
- [ ] With Lectrice open, start it again from the Start menu: the open window comes to the front (no second window).

## 4. Media keys

- [ ] While it plays, press the keyboard's play/pause key (and next, if there is one). Note whether they work. If
      not, that's fine for now: just tell me.

## 5. Export

- [ ] Export the book (or a chapter range) as M4B. **No black console window should flash up** while it works.
- [ ] When it's done: **Save as…** into `Music`, then **Show in folder**: Explorer opens with the file selected.
- [ ] Play the file in a player that shows chapters (for example VLC): the chapters are there.

## 6. Quit during an export

For this one a longer book works better: one of your own PDFs is fine.

- [ ] Start an export and close the window while it runs. A dialog says the export will continue next time: click
      **Quit**.
- [ ] Open Lectrice again: the export continues by itself and finishes.

## 7. A user folder with an accented name (only if you can)

Lectrice keeps its files in `%LOCALAPPDATA%\app.lectrice.desktop\`, inside your user folder. If the PC has (or you can
make) a Windows user whose name has a letter like `é` or `ö` (for example `Zoë`):

- [ ] Sign in as that user, install, download the model and play the test PDF. Does the voice work?

## 8. Uninstall

- [ ] Settings → Apps → Lectrice → Uninstall. Leave the **"Delete the application data"** box unticked.
- [ ] `%LOCALAPPDATA%\app.lectrice.desktop\` is still there (your books, the model and the exports are kept).
- [ ] Optional: install again: the library and the model are still there, no new download.

## 9. The phone helper's key (v0.2 and later)

Only once "Let my phone use this computer" has been turned on at least once.

- [ ] Open `%LOCALAPPDATA%\app.lectrice.desktop\link\identity.key` in Notepad: the first four characters are `LKD1`
      (the key is wrapped for your Windows user). If the file is exactly 32 bytes and doesn't start with `LKD1`,
      note it and send the log: Windows couldn't wrap the key.
- [ ] Close Lectrice and open it again: a phone that was paired still connects without pairing again.

## 10. The phone helper listens only on networks you allowed (v0.2 and later)

Lectrice tells networks apart by the router's hardware (MAC) address. This part reads Windows' network tables and
was never run on Windows before this test, so every line matters. You need your home Wi-Fi and a second network (a
phone hotspot is fine).

- [ ] On the home Wi-Fi: Settings → Phone → turn on "Let my phone use this computer". The tab shows the computer's
      address and "Pair a phone" (not "This computer isn't on a home network right now."). If it does say that while
      the internet works, note it and send the log (look for `windows_network`).
- [ ] In PowerShell: `Get-NetTCPConnection -LocalPort 47878 -State Listen`. There is one line, and its `LocalAddress`
      is the Wi-Fi's own address (`192.168.…` or `10.…`), not `0.0.0.0`.
- [ ] Pair the phone and listen to a page through the computer: it works as before.
- [ ] Switch the computer to the second network, wait 15 seconds: the tab shows a notice with the button
      **Use on this network too** and no "Pair a phone". Run the PowerShell line again: nothing is listening.
- [ ] Click **Use on this network too**: the computer's address shows again and the PowerShell line shows the new
      address.
- [ ] Back on the home Wi-Fi, wait 15 seconds: it listens again without asking.
- [ ] Turn on a VPN (if you use one) with the helper on: it still shows the home Wi-Fi's address, not the VPN's.
- [ ] Close Lectrice, open
      `%LOCALAPPDATA%\app.lectrice.desktop\link\settings.json` in Notepad: `allowedNetworks` holds two entries that
      look like `gw-xx:xx:xx:xx:xx:xx` (12 hex digits each), one per network you allowed.

Known limit: Lectrice doesn't read whether Windows marks a network as Public or Private. On a network you never
allowed it doesn't listen at all; on one you allowed, Windows Firewall still blocks phones if the network is Public.

## What to send back

- The ticked list, with a note for anything that didn't work.
- Screenshots of anything wrong (Win+Shift+S).
- The log file: `%LOCALAPPDATA%\app.lectrice.desktop\logs\` (paste that into Explorer's address bar; send the newest
  `lectrice.<date>.log` file). It holds only ids, counts, timings and errors, never text from your books.
- Your Windows version (Settings → System → About, e.g. "Windows 11 24H2").
