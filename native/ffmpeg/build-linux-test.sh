#!/usr/bin/env bash
# Builds the Windows flag set natively for Linux, plus ffprobe, so the core's export tests can run against it:
#   PATH="$PWD/native/bin/linux-test:$PATH" cargo test -p lectrice-infra --test export_ffmpeg -- --ignored
# Output: native/bin/linux-test/{ffmpeg,ffprobe}. Not shipped.
set -euo pipefail

FFMPEG_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=source.sh
. "$FFMPEG_DIR/source.sh"

OUT_DIR="$NATIVE_DIR/bin/linux-test"
WORK_DIR="$BUILD_DIR/linux"

# Only for ffprobe, which the tests use to read the finished M4B back.
PROBE_FLAGS=(--enable-ffprobe --enable-demuxer=mov --enable-decoder=aac --enable-parser=aac)

prepare_source
rm -rf "$WORK_DIR"
mkdir -p "$WORK_DIR" "$OUT_DIR"
mapfile -t flags < <(shared_flags)
(
  cd "$WORK_DIR"
  "$SOURCE_DIR/configure" --prefix="$WORK_DIR/prefix" "${flags[@]}" "${PROBE_FLAGS[@]}"
  make -j"$(nproc)"
  make install
)
install -m 755 "$WORK_DIR/prefix/bin/ffmpeg" "$WORK_DIR/prefix/bin/ffprobe" "$OUT_DIR/"
ls -l "$OUT_DIR"
