#!/usr/bin/env bash
# `cargo tauri build` without this machine's absolute paths (/home/<user>/...) in the app binary: rustc remaps them,
# like the main repo's backend/build-release.sh (Cargo's trim-paths isn't stable yet). The folder holding this repo
# (and the main repo next to it, for local builds) becomes /src. Extra arguments go to `cargo tauri build`,
# e.g. `scripts/build-release.sh --bundles rpm`. The AppImage needs `patchelf` on PATH.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
# rustc applies the last prefix that matches, so the most specific comes last.
remaps=("--remap-path-prefix=$HOME=/home" "--remap-path-prefix=$cargo_home=/cargo" "--remap-path-prefix=$(dirname "$ROOT")=/src")

# The AppImage carries only the GStreamer plugins the page's <audio> needs (WAV, speed without a pitch change, the
# sound servers), not every plugin of the build system. Debian and Fedora keep them in different folders.
GST_PLUGINS=(coreelements typefindfunctions playback app wavparse audioconvert audioresample volume audiofx autodetect pulseaudio pipewire alsa)
first_dir() { for dir in "$@"; do [ -d "$dir" ] && { echo "$dir"; return; }; done; }
system_plugins="$(first_dir "/usr/lib/$(uname -m)-linux-gnu/gstreamer-1.0" /usr/lib64/gstreamer-1.0 /usr/lib/gstreamer-1.0)"
gst_plugins_dir="$(mktemp -d)"
trap 'rm -rf "$gst_plugins_dir"' EXIT
for plugin in "${GST_PLUGINS[@]}"; do
  [ -f "$system_plugins/libgst$plugin.so" ] || { echo "GStreamer plugin not installed: $plugin" >&2; exit 1; }
  ln -s "$system_plugins/libgst$plugin.so" "$gst_plugins_dir/"
done
export GSTREAMER_PLUGINS_DIR="$gst_plugins_dir"
GSTREAMER_HELPERS_DIR="$(first_dir "/usr/lib/$(uname -m)-linux-gnu/gstreamer1.0/gstreamer-1.0" /usr/libexec/gstreamer-1.0)"
export GSTREAMER_HELPERS_DIR

cd "$ROOT"
CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${remaps[*]}")" cargo tauri build "$@"
