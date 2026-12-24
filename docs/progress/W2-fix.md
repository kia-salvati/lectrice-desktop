# W2-fix · The Windows installer installed nothing (Opus, 2026-10-25)

## Bug (W3, a real Windows PC)

The wizard ended with "Completed", but its details list had only "Completed", `%LOCALAPPDATA%\Lectrice` didn't exist,
and the desktop shortcut pointed to a missing `lectrice.exe`. Defender removed nothing.

## Cause

The cross-build mixed **Fedora's `makensis`** with **stubs from the official NSIS 3.11 zip**, and the two are built with
different settings:

| | `NSIS_MAX_STRLEN` | `NSIS_CONFIG_LOG` |
|---|---|---|
| Fedora `makensis` (`makensis -HDRINFO`) | 8192 | yes |
| Official zip (`Bin/makensis.exe` symbol list; its stubs match it) | 1024 | no |

Each section entry in the installer header holds a name of `NSIS_MAX_STRLEN` characters
(`Source/exehead/fileform.h`), so makensis wrote 16,408-byte sections while the stub reads 2,072-byte ones. Disassembly
of the stub inside the broken installer shows `imul $0x818` (2,072) for the section index; the stub of the fixed one
shows `imul $0x4018` (16,408). Off by that stride, the stub reads every section after the first from inside the first
one's (empty) name buffer: code size 0. So:

- Section 0 (`WebView2`, a check that prints nothing when WebView2 is there) ran.
- Section 1 (`Install`: `SetOutPath $INSTDIR`, every `File`, the uninstaller, the registry keys, the Start menu
  shortcut) was empty: no files, no details lines, no entry in Installed apps.
- The desktop shortcut comes from a *function* (the finish page's `MUI_FINISHPAGE_SHOWREADME_FUNCTION
  CreateOrUpdateDesktopShortcut`), not a section, so it still ran and pointed at `$INSTDIR\lectrice.exe`.

That matches every symptom. The files were in the installer the whole time (`7z l` lists them), and the `.nsi` Tauri
writes was fine (`$INSTDIR` = `$LOCALAPPDATA\Lectrice` for `currentUser`; `File` sources as Linux paths are read at
build time, which is normal). Ruled out: `RequestExecutionLevel` (user, right for per-user), `NSISDIR`/plugin paths
(plugins were packed and the pages worked), the WebView2 section (it can only `Quit` after an error dialog).

## Fix

`native/fetch.sh win-x64` no longer uses the NSIS zip. It copies the installed `/usr/share/nsis` to
`native/lib/win-x64/nsis/` and adds the x86 stubs and plugins from **Fedora's own `mingw32-nsis` rpm**, which is the same
source rpm and build as the installed `mingw-nsis-base` (the makensis). Checks: the installed `mingw-nsis-base` must be
the pinned `3.11-3.fc44`; the rpm is fetched with `dnf download` (no sudo), checked against its pin in
`native/SHA256SUMS` (`ec4de035…019eb5`, replaces the zip's line) and Fedora 44's signature (`rpm -K`). The `makensis`
wrapper in `scripts/build-windows.sh` is unchanged (it still points `NSISDIR` at that folder). The zip download was
deleted.

The other way would be `sudo dnf install mingw32-nsis` and dropping the wrapper; this keeps the build root-free and
pinned.

## Rebuilt and checked (static; no Wine)

`LECTRICE_MAIN_DIR=../lectrice scripts/build-windows.sh`: ok.

| Check | Result |
|---|---|
| Installer | `Lectrice_0.1.0_x64-setup.exe`, 13,741,112 B, sha256 `57add5611422544771d4a0bac4149f3379e0c81c0faeb017618d31bf4eb5692b` |
| Stub's section size | `0x4018`, the same as makensis writes (was `0x818`) |
| Packed files (`7z x`) | `lectrice.exe` (same as the build output apart from Tauri's 3-byte bundle-type patch), `native/pdfium.dll` and `native/ffmpeg.exe` (byte-identical to the pinned ones), 43 license files; plugins `System`, `nsDialogs`, `StartMenu`, `NSISdl` byte-identical to Fedora's x86-unicode ones, plus `nsis_tauri_utils` |
| `installer.nsi` | `currentUser` → `StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"` = `%LOCALAPPDATA%\Lectrice`; `Section Install` starts with `SetOutPath $INSTDIR`, then `File` for the exe and every resource; shortcuts target `$INSTDIR\lectrice.exe`; `WriteUninstaller "$INSTDIR\uninstall.exe"` |
| Details list | `File` prints `Extract: …` lines by default, now that the section runs |

`release-for-windows/` has the new installer, the updated checklist and a new `SHA256SUMS`.
The build used the frontend from `../lectrice` as it was at the time (another agent may be editing it).

## For the user (W3)

1. Remove the broken install: only the desktop **Lectrice** shortcut exists; delete it. Nothing else was installed
   (no files, no Installed apps entry).
2. Copy the new `release-for-windows/` folder over; `Get-FileHash` must give `57add561…5692b` (since D9: `04c73a0b…17c9fb`, see `W2.md`).
3. Install. In the finished wizard, **Show details** lists `Extract: lectrice.exe` etc. The app is in
   `%LOCALAPPDATA%\Lectrice` (`C:\Users\<you>\AppData\Local\Lectrice`) with `lectrice.exe`, `uninstall.exe`,
   `native\pdfium.dll`, `native\ffmpeg.exe` and `licenses\`. These lines are now in §1 of the checklist.

## Left

- A Fedora update of `mingw-nsis-base` stops `fetch.sh` with a message: update `NSIS_RPM_NEVRA`/`NSIS_BASE_NEVRA` and
  the pin together.
- CI release installers (W4) build on Windows with Tauri's own NSIS, which has matching stubs; this only affected the
  Linux cross-build.
