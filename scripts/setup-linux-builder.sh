#!/usr/bin/env bash
# Makes a fresh Ubuntu 22.04 container ready for scripts/build-release.sh: system packages (signed by Ubuntu), and Node, Rust and
# Tauri's command line at fixed versions. Node and rustup are checked against the SHA-256 their projects publish; rustup checks the
# toolchain, and Cargo every crate of tauri-cli against its lock file.
set -euo pipefail

NODE_VERSION=22.23.1
NODE_SHA256=7a8cb04b4a1df4eaf432125324b81b29a088e73570a23259a8de1c65d07fc129
RUSTUP_VERSION=1.29.0
RUSTUP_SHA256=4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10
RUST_VERSION=1.99.1
TAURI_CLI_VERSION=2.12.4

[ -f /.dockerenv ] || [ -f /run/.containerenv ] || { echo "This installs packages; run it in a container." >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
# No `patchelf`: Ubuntu 22.04's is old, and build-release.sh takes the one inside linuxdeploy.
apt-get install -qy --no-install-recommends build-essential pkg-config file \
  libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libdbus-1-dev libgirepository1.0-dev librsvg2-common glib-networking xdg-utils \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-alsa gstreamer1.0-pipewire \
  rpm rpm2cpio cpio

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fetch_checked() {
  curl -fsSL --proto '=https' --retry 5 -o "$work/$2" "$1"
  echo "$3  $work/$2" | sha256sum --check --quiet --strict
}

fetch_checked "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-x64.tar.gz" node.tar.gz "$NODE_SHA256"
tar -xzf "$work/node.tar.gz" -C /usr/local --strip-components=1 --no-same-owner

fetch_checked "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" rustup-init "$RUSTUP_SHA256"
chmod +x "$work/rustup-init"
"$work/rustup-init" -y --no-modify-path --profile minimal --default-toolchain "$RUST_VERSION"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if [ -n "${GITHUB_PATH:-}" ]; then echo "${CARGO_HOME:-$HOME/.cargo}/bin" >>"$GITHUB_PATH"; fi

cargo install tauri-cli --locked --version "=$TAURI_CLI_VERSION"

getconf GNU_LIBC_VERSION
node --version
rustc --version
cargo tauri --version
