#!/usr/bin/env bash
# Builds the Windows installer on Windows with Microsoft's own compiler, in Git Bash (.github/workflows/windows-release.yml).
# scripts/build-windows.sh makes the same installer on Linux. Needs native/bin/win-x64/ffmpeg.exe (native/ffmpeg/build-windows.sh),
# Node, Rust, Tauri's command line and 7-Zip. Extra arguments go to `cargo tauri build`.
set -euo pipefail
[ "${OS:-}" = Windows_NT ] || { echo "This builds on Windows; on Linux take scripts/build-windows.sh." >&2; exit 1; }
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="x86_64-pc-windows-msvc"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$ROOT"

checked_download() {
  local url="$1" sha256="$2" file="$3"
  [ -f "$file" ] || { curl -fsSL --proto '=https' --retry 5 --retry-all-errors -o "$file.part" "$url" && mv "$file.part" "$file"; }
  echo "$sha256  $file" | sha256sum --check --quiet --strict
}
pin_of() { awk -v file="$1" '$2 == file { print $1 }' native/SHA256SUMS; }

# The Windows part of native/fetch.sh without its installer tools for Linux. Versions and addresses come from there.
eval "$(grep -E '^(SHERPA_VERSION|SHERPA_RELEASES|PDFIUM_RELEASES)=' native/fetch.sh)"
sherpa="sherpa-onnx-v$SHERPA_VERSION-win-x64-static-MT-Release-lib.tar.bz2"
mkdir -p native/downloads native/lib/win-x64
checked_download "$SHERPA_RELEASES/$sherpa" "$(pin_of "downloads/$sherpa")" "native/downloads/$sherpa"
checked_download "$PDFIUM_RELEASES/pdfium-win-x64.tgz" "$(pin_of downloads/pdfium-win-x64.tgz)" native/downloads/pdfium-win-x64.tgz
echo "$(pin_of bin/win-x64/ffmpeg.exe)  native/bin/win-x64/ffmpeg.exe" | sha256sum --check --quiet --strict
mkdir "$work/pdfium"
tar -xzf native/downloads/pdfium-win-x64.tgz -C "$work/pdfium" bin/pdfium.dll LICENSE licenses
rm -rf native/lib/win-x64 && mkdir -p native/lib/win-x64/pdfium-licenses
mv "$work/pdfium/bin/pdfium.dll" native/lib/win-x64/
mv "$work/pdfium/LICENSE" "$work/pdfium/licenses" native/lib/win-x64/pdfium-licenses/

# Tauri would download the program that packs the installer by itself and check it with SHA-1. These are the files it looks for, checked with
# the SHA-256 that GitHub shows (addresses and versions of tauri-bundler 2.10.x). It replaces them when it wants others.
NSIS_VERSION=3.13
NSIS_URL="https://github.com/tauri-apps/binary-releases/releases/download/nsis-$NSIS_VERSION/nsis-$NSIS_VERSION.zip"
NSIS_SHA256=ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8
NSIS_PLUGIN_URL=https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll
NSIS_PLUGIN_SHA256=5ba143b5db4a87d32d6e7802e033330aae56cbceabe0d1e3ba41948385ad4709
tauri_tools="$(cygpath -u "$LOCALAPPDATA")/tauri"
rm -rf "$tauri_tools/NSIS" && mkdir -p "$tauri_tools"
checked_download "$NSIS_URL" "$NSIS_SHA256" "$work/nsis.zip"
7z x -y -bso0 -o"$(cygpath -m "$work")" "$(cygpath -m "$work/nsis.zip")"
mv "$work/nsis-$NSIS_VERSION" "$tauri_tools/NSIS"
mkdir -p "$tauri_tools/NSIS/Plugins/x86-unicode/additional"
checked_download "$NSIS_PLUGIN_URL" "$NSIS_PLUGIN_SHA256" "$tauri_tools/NSIS/Plugins/x86-unicode/additional/nsis_tauri_utils.dll"

scripts/build-frontend.sh
scripts/licenses.sh "$TARGET"
# Done above: Windows would hand these scripts to cmd.
echo '{ "build": { "beforeBuildCommand": null } }' >"$work/no-page.json"

# No paths of this machine in the programs. rustc applies the last prefix that matches, so the most specific comes last.
home="$(cygpath -w "$HOME")"
cargo_home="$(cygpath -w "${CARGO_HOME:-$HOME/.cargo}")"
source_home="$(cygpath -w "$(dirname "$ROOT")")"
[[ "$home$cargo_home$source_home" != *" "* ]] || { echo "RUSTFLAGS can't hold paths with spaces" >&2; exit 1; }
export RUSTFLAGS="--remap-path-prefix=$home=/home --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$source_home=/src"
# Git Bash would turn the `/home` in it into a folder of its own.
export MSYS2_ENV_CONV_EXCL=RUSTFLAGS
# Without this sherpa-onnx's build script downloads the archive itself and doesn't check it.
SHERPA_ONNX_ARCHIVE_DIR="$(cygpath -m "$ROOT/native/downloads")"
export SHERPA_ONNX_ARCHIVE_DIR

# The PDF worker and the voice go beside the app, with the C runtime linked in like the app's (`staticVCRuntime`). Each in a build of its
# own: built together they would share their features, and the PDF worker would get the speech library.
mkdir -p src-tauri/binaries
for program in pdf-worker voice; do
  RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static" cargo build --locked --release --target "$TARGET" -p "lectrice-desktop-$program"
  cp "target/$TARGET/release/lectrice-$program.exe" "src-tauri/binaries/lectrice-$program-$TARGET.exe"
done
cargo tauri build --target "$TARGET" --config src-tauri/tauri.worker.conf.json --config "$(cygpath -m "$work/no-page.json")" "$@" -- --locked
echo "$NSIS_PLUGIN_SHA256  $tauri_tools/NSIS/Plugins/x86-unicode/additional/nsis_tauri_utils.dll" | sha256sum --check --quiet --strict ||
  { echo "Tauri took other installer tools than the checked ones: update the pins above." >&2; exit 1; }
