#!/usr/bin/env bash
# Cross-builds the Windows NSIS installer here on Linux (spec §13): cargo-xwin links against the MSVC CRT and Windows
# SDK it downloaded, and Fedora's makensis uses the NSIS data native/fetch.sh unpacked. Needs clang, lld, llvm,
# mingw64-nsis and cargo-xwin, and native/ffmpeg/build-windows.sh run once. Paths are remapped like
# build-release.sh does; cargo-xwin adds its own flags to RUSTFLAGS (CARGO_ENCODED_RUSTFLAGS would replace them).
# Extra arguments go to `cargo tauri build`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="x86_64-pc-windows-msvc"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
# rustc applies the last prefix that matches, so the most specific comes last.
remaps=("--remap-path-prefix=$HOME=/home" "--remap-path-prefix=$cargo_home=/cargo" "--remap-path-prefix=$(dirname "$ROOT")=/src")

# onnxruntime.lib asks for `PathCch.lib`; xwin's SDK has it only as `pathcch.lib`, and Linux file names are
# case-sensitive. A folder with that one alias goes on the linker's search path.
sdk_lib="${XWIN_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/cargo-xwin/xwin}/sdk/lib/um/x86_64"
[ -f "$sdk_lib/pathcch.lib" ] || { echo "no $sdk_lib/pathcch.lib: run any cargo xwin build once so it downloads the SDK" >&2; exit 1; }
lib_aliases="$ROOT/target/xwin-lib-aliases"
mkdir -p "$lib_aliases" && ln -sf "$sdk_lib/pathcch.lib" "$lib_aliases/PathCch.lib"

[[ "$HOME$cargo_home$ROOT" != *" "* ]] || { echo "RUSTFLAGS can't hold paths with spaces: $ROOT" >&2; exit 1; }

# Checks every pinned Windows input, ffmpeg.exe included, so a changed file never reaches the installer.
"$ROOT/native/fetch.sh" win-x64
# Without this sherpa-onnx's build script downloads the archive itself and doesn't check it.
export SHERPA_ONNX_ARCHIVE_DIR="$ROOT/native/downloads"
# Tauri runs `makensis` from PATH with NSISDIR removed, so a wrapper first on PATH sets it.
nsis_bin="$ROOT/target/nsis-bin"
mkdir -p "$nsis_bin"
printf '#!/bin/sh\nNSISDIR=%q exec %q "$@"\n' "$ROOT/native/lib/win-x64/nsis" "$(command -v makensis)" > "$nsis_bin/makensis"
chmod +x "$nsis_bin/makensis"
export PATH="$nsis_bin:$PATH"

cd "$ROOT"
export RUSTFLAGS="${remaps[*]} -Lnative=$lib_aliases"
# The PDF worker and the voice are programs of their own beside the app in the installer (Tauri sidecars, named with the target triple
# here), with the C runtime linked in like the app's (`staticVCRuntime`). Built one by one, as in build-release.sh.
mkdir -p src-tauri/binaries
for program in pdf-worker voice; do
  RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static" cargo xwin build --locked --release --target "$TARGET" -p "lectrice-desktop-$program"
  install -m 755 "target/$TARGET/release/lectrice-$program.exe" "src-tauri/binaries/lectrice-$program-$TARGET.exe"
done
cargo tauri build --runner cargo-xwin --target "$TARGET" --config src-tauri/tauri.worker.conf.json "$@" -- --locked
