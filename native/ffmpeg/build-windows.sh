#!/usr/bin/env bash
# Cross-builds one static, LGPL ffmpeg.exe for Windows x64 with Fedora's mingw toolchain.
# Needs: sudo dnf install mingw64-gcc mingw64-winpthreads-static
# Output: native/bin/win-x64/ffmpeg.exe, checked against its pin in native/SHA256SUMS (the build is reproducible).
set -euo pipefail

FFMPEG_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=source.sh
. "$FFMPEG_DIR/source.sh"

CROSS_PREFIX=x86_64-w64-mingw32-
OUT_DIR="$NATIVE_DIR/bin/win-x64"
WORK_DIR="$BUILD_DIR/windows"

command -v "${CROSS_PREFIX}gcc" >/dev/null || { echo "missing ${CROSS_PREFIX}gcc: sudo dnf install mingw64-gcc mingw64-winpthreads-static" >&2; exit 1; }

PLATFORM_FLAGS=(
  --target-os=mingw32
  --arch=x86_64
  --cross-prefix="$CROSS_PREFIX"
  --extra-ldflags=-static
)
# ld and strip write this instead of the build time into the PE header, so rebuilding gives the same SHA-256.
export SOURCE_DATE_EPOCH=0

prepare_source
rm -rf "$WORK_DIR"
mkdir -p "$WORK_DIR" "$OUT_DIR"
mapfile -t flags < <(shared_flags)
(
  cd "$WORK_DIR"
  # A relative source path, no --prefix and the prefix map (given to make, so it's not in the configuration
  # string) keep this machine's paths out of the exe.
  "../src/ffmpeg-$FFMPEG_VERSION/configure" "${flags[@]}" "${PLATFORM_FLAGS[@]}"
  make -j"$(nproc)" ECFLAGS="-ffile-prefix-map=$SOURCE_DIR=ffmpeg-$FFMPEG_VERSION" ffmpeg.exe
)
install -m 755 "$WORK_DIR/ffmpeg.exe" "$OUT_DIR/"
ls -l "$OUT_DIR/ffmpeg.exe"
sha256sum "$OUT_DIR/ffmpeg.exe"
# A different hash means the source, flags or mingw toolchain changed: check why, then re-pin on purpose.
(cd "$NATIVE_DIR" && grep -F "  bin/win-x64/ffmpeg.exe" SHA256SUMS | sha256sum --check --strict)
