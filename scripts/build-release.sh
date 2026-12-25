#!/usr/bin/env bash
# `cargo tauri build` without this machine's absolute paths (/home/<user>/...) in the app binary: rustc remaps them,
# like the main repo's backend/build-release.sh (Cargo's trim-paths isn't stable yet). The folder holding this repo
# (and the main repo next to it, for local builds) becomes /src. The .deb and .rpm ask for the glibc this build needs, so a
# release is built on an old system (.github/workflows/linux-release.yml). Extra arguments go to `cargo tauri bundle`,
# e.g. `scripts/build-release.sh --bundles rpm`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
# rustc applies the last prefix that matches, so the most specific comes last.
remaps=("--remap-path-prefix=$HOME=/home" "--remap-path-prefix=$cargo_home=/cargo" "--remap-path-prefix=$(dirname "$ROOT")=/src")
work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT

# Tauri downloads its AppImage tools into ~/.cache/tauri on the first AppImage build without checking them. They are
# fetched here first and checked against GitHub's published digests (names and URLs of tauri-bundler 2.10.x).
TAURI_TOOLS="${XDG_CACHE_HOME:-$HOME/.cache}/tauri"
APPRUN_URL=https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
APPRUN_SHA256=f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f
LINUXDEPLOY_URL=https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage
LINUXDEPLOY_SHA256=36a2d7e274d12e1050d0e9ecfe11d339ed54720b2bec464c286d53f8b07f5c62
# What every AppImage starts with, so the first code that runs on another computer. A "continuous" build: a newer upload fails the
# check, and the pin must be updated after checking the new digest. This one names commit fedfad5,
# and is the one of the AppImages we built since v0.2.0. Its own checksum (`.digest_md5`) is still blank, the packer fills it in.
APPIMAGE_RUNTIME_URL=https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64
APPIMAGE_RUNTIME_SHA256=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
APPIMAGE_RUNTIME_BYTES=944632
APPIMAGE_RUNTIME_DIGEST_OFFSET=932096
APPIMAGE_RUNTIME_DIGEST_BYTES=16
# Tauri blanks the AppImage magic (bytes 8-10, "AI" 0x02) of its linuxdeploy copy; the check puts it back first.
APPIMAGE_MAGIC='AI\x02'
APPIMAGE_MAGIC_OFFSET=8

sha256_of() {
  local file="$1" restore_magic="$2"
  if [ "$restore_magic" = yes ]; then
    cp "$file" "$work_dir/magic-check"
    printf "$APPIMAGE_MAGIC" | dd of="$work_dir/magic-check" bs=1 seek="$APPIMAGE_MAGIC_OFFSET" conv=notrunc status=none
    file="$work_dir/magic-check"
  fi
  sha256sum "$file" | cut -d' ' -f1
}

# Downloads `name` when missing; fails when the copy (cached or new) doesn't match its digest.
checked_tool() {
  local name="$1" url="$2" sha256="$3" restore_magic="$4" path="$TAURI_TOOLS/$1"
  if [ ! -f "$path" ]; then
    mkdir -p "$TAURI_TOOLS"
    curl -fsSL --proto '=https' -o "$work_dir/$name" "$url"
    [ "$(sha256_of "$work_dir/$name" no)" = "$sha256" ] || { echo "Downloaded $name doesn't match its SHA-256; not used." >&2; exit 1; }
    install -m 755 "$work_dir/$name" "$path"
  fi
  [ "$(sha256_of "$path" "$restore_magic")" = "$sha256" ] || { echo "$path doesn't match its SHA-256; delete it and run again." >&2; exit 1; }
}
checked_tool AppRun-x86_64 "$APPRUN_URL" "$APPRUN_SHA256" no
checked_tool linuxdeploy-07333c6-x86_64.AppImage "$LINUXDEPLOY_URL" "$LINUXDEPLOY_SHA256" yes
checked_tool type2-runtime-x86_64 "$APPIMAGE_RUNTIME_URL" "$APPIMAGE_RUNTIME_SHA256" no
# Without this the packer downloads one itself and doesn't check it.
export LDAI_RUNTIME_FILE="$TAURI_TOOLS/type2-runtime-x86_64"

# Fails when the AppImage starts with anything but that runtime.
check_runtime_of() {
  local start="$work_dir/appimage-start"
  head -c "$APPIMAGE_RUNTIME_BYTES" "$1" >"$start"
  dd if=/dev/zero of="$start" bs=1 seek="$APPIMAGE_RUNTIME_DIGEST_OFFSET" count="$APPIMAGE_RUNTIME_DIGEST_BYTES" conv=notrunc status=none
  [ "$(sha256_of "$start" no)" = "$APPIMAGE_RUNTIME_SHA256" ] || { echo "$1 starts with another runtime than the checked one; don't use it." >&2; exit 1; }
}

# Tauri gets a folder of checked tools for this build only. It would download the program that packs the AppImage by itself; the same one is
# inside the checked linuxdeploy, and a small script at the name Tauri looks for calls that.
(cd "$work_dir" && "$TAURI_TOOLS/linuxdeploy-07333c6-x86_64.AppImage" --appimage-extract >/dev/null)
linuxdeploy_dir="$work_dir/squashfs-root"
packer="$linuxdeploy_dir/plugins/linuxdeploy-plugin-appimage/usr/bin/linuxdeploy-plugin-appimage"
[ -x "$packer" ] || { echo "linuxdeploy has no $packer inside." >&2; exit 1; }
tools="$work_dir/cache/tauri"
mkdir -p "$tools"
cp "$TAURI_TOOLS/AppRun-x86_64" "$TAURI_TOOLS/linuxdeploy-07333c6-x86_64.AppImage" "$tools/"
printf '#!/bin/sh\nexec "%s" "$@"\n' "$packer" >"$tools/linuxdeploy-plugin-appimage.AppImage"
chmod +x "$tools/linuxdeploy-plugin-appimage.AppImage"

# Tauri's GStreamer plugin needs `patchelf`. Without a system one, the copy inside the checked linuxdeploy is used.
if ! command -v patchelf >/dev/null; then
  mkdir -p "$work_dir/bin"
  cp "$linuxdeploy_dir/usr/bin/patchelf" "$work_dir/bin/"
  export PATH="$work_dir/bin:$PATH"
fi

# The AppImage carries only the GStreamer plugins the page's <audio> needs (WAV, speed without a pitch change, the
# sound servers), not every plugin of the build system. Debian and Fedora keep them in different folders.
GST_PLUGINS=(coreelements typefindfunctions playback app wavparse audioconvert audioresample volume audiofx autodetect pulseaudio pipewire alsa)
first_dir() { for dir in "$@"; do [ -d "$dir" ] && { echo "$dir"; return; }; done; }
system_plugins="$(first_dir "/usr/lib/$(uname -m)-linux-gnu/gstreamer-1.0" /usr/lib64/gstreamer-1.0 /usr/lib/gstreamer-1.0)"
gst_plugins_dir="$work_dir/gst-plugins"
mkdir "$gst_plugins_dir"
for plugin in "${GST_PLUGINS[@]}"; do
  [ -f "$system_plugins/libgst$plugin.so" ] || { echo "GStreamer plugin not installed: $plugin" >&2; exit 1; }
  ln -s "$system_plugins/libgst$plugin.so" "$gst_plugins_dir/"
done
export GSTREAMER_PLUGINS_DIR="$gst_plugins_dir"
GSTREAMER_HELPERS_DIR="$(first_dir "/usr/lib/$(uname -m)-linux-gnu/gstreamer1.0/gstreamer-1.0" /usr/libexec/gstreamer-1.0)"
export GSTREAMER_HELPERS_DIR

# Checks every pinned Linux input (pdfium, the sherpa-onnx archive), so a changed file never reaches a package.
"$ROOT/native/fetch.sh" linux-x64
# Without this sherpa-onnx's build script downloads the archive itself and doesn't check it.
export SHERPA_ONNX_ARCHIVE_DIR="$ROOT/native/downloads"

cd "$ROOT"
rustflags="$(IFS=$'\x1f'; echo "${remaps[*]}")"
# The PDF worker and the voice are programs of their own beside the app in every bundle (Tauri sidecars, named with the target triple
# here). Built one by one: together Cargo would give each of them the parts of the core that only the other one needs.
CARGO_ENCODED_RUSTFLAGS="$rustflags" cargo build --locked --release -p lectrice-desktop-pdf-worker
CARGO_ENCODED_RUSTFLAGS="$rustflags" cargo build --locked --release -p lectrice-desktop-voice
triple="$(rustc -vV | sed -n 's/^host: //p')"
mkdir -p src-tauri/binaries
for program in lectrice-pdf-worker lectrice-voice; do install -m 755 "target/release/$program" "src-tauri/binaries/$program-$triple"; done
CARGO_ENCODED_RUSTFLAGS="$rustflags" cargo tauri build --no-bundle --config src-tauri/tauri.worker.conf.json -- --locked
node scripts/linux-needs.mjs depends src-tauri/tauri.linux.conf.json \
  target/release/lectrice target/release/lectrice-pdf-worker target/release/lectrice-voice native/lib/linux-x64/libpdfium.so >"$work_dir/depends.json"
# The system's programs that the app starts, see that script.
node -p 'JSON.stringify({ bundle: { linux: { appimage: { files: Object.fromEntries(process.argv.slice(2).map((name) => ["/usr/bin/" + name, process.argv[1]])) } } } })' \
  "$ROOT/scripts/appimage-system-program.sh" ffmpeg xdg-open gio firewall-cmd >"$work_dir/system-programs.json"
XDG_CACHE_HOME="$work_dir/cache" cargo tauri bundle --config src-tauri/tauri.worker.conf.json --config "$work_dir/depends.json" --config "$work_dir/system-programs.json" "$@"
[ "$(head -c 2 "$tools/linuxdeploy-plugin-appimage.AppImage")" = "#!" ] || { echo "Tauri took another AppImage packer than the checked one." >&2; exit 1; }
for appimage in target/release/bundle/appimage/*.AppImage; do
  if [ -f "$appimage" ]; then check_runtime_of "$appimage"; fi
done
