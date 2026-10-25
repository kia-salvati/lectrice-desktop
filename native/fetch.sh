#!/usr/bin/env bash
# Downloads the pinned native libraries for one target (the projects' GitHub releases) into native/downloads/,
# checks each archive against native/SHA256SUMS, and unpacks pdfium and its licenses into native/lib/<target>/
# (all gitignored); for win-x64 also checks our ffmpeg.exe and sets up the NSIS data the installer build uses.
# The sherpa-onnx archive stays packed: the build reads it through SHERPA_ONNX_ARCHIVE_DIR=native/downloads.
# Usage: native/fetch.sh [linux-x64|win-x64]   (default linux-x64)
set -euo pipefail

TARGET="${1:-linux-x64}"
NATIVE_DIR="$(cd "$(dirname "$0")" && pwd)"
DOWNLOADS_DIR="$NATIVE_DIR/downloads"
LIB_DIR="$NATIVE_DIR/lib/$TARGET"
SHERPA_VERSION="1.13.8"
SHERPA_RELEASES="https://github.com/k2-fsa/sherpa-onnx/releases/download/v$SHERPA_VERSION"
PDFIUM_RELEASES="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/7881"

case "$TARGET" in
  linux-x64)
    SHERPA_ARCHIVE="sherpa-onnx-v$SHERPA_VERSION-linux-x64-static-lib.tar.bz2"
    PDFIUM_MEMBER="lib/libpdfium.so"
    ;;
  win-x64)
    SHERPA_ARCHIVE="sherpa-onnx-v$SHERPA_VERSION-win-x64-static-MT-Release-lib.tar.bz2"
    PDFIUM_MEMBER="bin/pdfium.dll"
    ;;
  *)
    echo "unknown target: $TARGET (expected linux-x64 or win-x64)" >&2
    exit 1
    ;;
esac
PDFIUM_ARCHIVE="pdfium-$TARGET.tgz"
# Windows only. FFmpeg is our own build (native/ffmpeg/build-windows.sh), pinned like the downloads.
FFMPEG_EXE="bin/win-x64/ffmpeg.exe"
# The x86 stubs and plugins Fedora's makensis lacks, for cross-building the installer. They must come from the same
# build as makensis: stubs from another build (e.g. the official NSIS zip, NSIS_MAX_STRLEN 1024 vs Fedora's 8192)
# misread the sections and install nothing. So this is Fedora's mingw32-nsis of the installed mingw-nsis-base.
NSIS_RPM_NEVRA="mingw32-nsis-3.11-3.fc44"
NSIS_BASE_NEVRA="mingw-nsis-base-3.11-3.fc44"
NSIS_RPM="$NSIS_RPM_NEVRA.noarch.rpm"
NSIS_SYSTEM_DIR="/usr/share/nsis"

fetch() {
  local url="$1" name="$2"
  if [ ! -f "$DOWNLOADS_DIR/$name" ]; then
    echo "Downloading $name"
    # A stalled transfer (under 10 kB/s for 60 s) is retried, resuming from the bytes already in the .part file.
    curl -fL --retry 10 --retry-all-errors --speed-limit 10000 --speed-time 60 -C - -o "$DOWNLOADS_DIR/$name.part" "$url"
    mv "$DOWNLOADS_DIR/$name.part" "$DOWNLOADS_DIR/$name"
  fi
}

verify_pinned() {
  local path="$1" line
  line="$(grep -F "  $path" "$NATIVE_DIR/SHA256SUMS")" || { echo "not pinned in SHA256SUMS: $path" >&2; exit 1; }
  (cd "$NATIVE_DIR" && printf '%s\n' "$line" | sha256sum --check --quiet --strict)
}

verify_download() {
  verify_pinned "downloads/$1" || { rm -f "$DOWNLOADS_DIR/$1"; exit 1; }
}

mkdir -p "$DOWNLOADS_DIR"
fetch "$SHERPA_RELEASES/$SHERPA_ARCHIVE" "$SHERPA_ARCHIVE"
fetch "$PDFIUM_RELEASES/$PDFIUM_ARCHIVE" "$PDFIUM_ARCHIVE"
verify_download "$SHERPA_ARCHIVE"
verify_download "$PDFIUM_ARCHIVE"

# Only the named members are extracted, into an empty folder.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -xzf "$DOWNLOADS_DIR/$PDFIUM_ARCHIVE" -C "$work" "$PDFIUM_MEMBER" LICENSE licenses
rm -rf "$LIB_DIR" && mkdir -p "$LIB_DIR/pdfium-licenses"
mv "$work/$PDFIUM_MEMBER" "$LIB_DIR/"
mv "$work/LICENSE" "$work/licenses" "$LIB_DIR/pdfium-licenses/"

if [ "$TARGET" = win-x64 ]; then
  [ -f "$NATIVE_DIR/$FFMPEG_EXE" ] || { echo "$FFMPEG_EXE is missing: run native/ffmpeg/build-windows.sh" >&2; exit 1; }
  verify_pinned "$FFMPEG_EXE" || { echo "$FFMPEG_EXE doesn't match its pin: rebuild it with native/ffmpeg/build-windows.sh" >&2; exit 1; }
  installed="$(rpm -q mingw-nsis-base)" || { echo "makensis is missing: sudo dnf install mingw64-nsis" >&2; exit 1; }
  [ "$installed" = "$NSIS_BASE_NEVRA.x86_64" ] || {
    echo "makensis is $installed, the pinned stubs are $NSIS_RPM_NEVRA: update NSIS_RPM_NEVRA and its pin" >&2; exit 1; }
  # dnf takes it from the system's Fedora mirrors; the pin and Fedora's signature (rpm -K) both check it.
  [ -f "$DOWNLOADS_DIR/$NSIS_RPM" ] || dnf download --quiet --destdir "$DOWNLOADS_DIR" "$NSIS_RPM_NEVRA"
  verify_download "$NSIS_RPM"
  rpm -K --quiet "$DOWNLOADS_DIR/$NSIS_RPM" || { echo "bad signature: $NSIS_RPM" >&2; rm -f "$DOWNLOADS_DIR/$NSIS_RPM"; exit 1; }
  (cd "$work" && rpm2cpio "$DOWNLOADS_DIR/$NSIS_RPM" | cpio -idm --quiet "./usr/share/nsis/*")
  cp -r "$NSIS_SYSTEM_DIR" "$LIB_DIR/nsis"
  cp -r "$work$NSIS_SYSTEM_DIR/." "$LIB_DIR/nsis/"
fi

ls -l "$LIB_DIR"
