#!/usr/bin/env bash
# Makes a GitHub Windows machine ready for scripts/build-windows-msvc.sh: Node, Rust and Tauri's command line at the versions of
# setup-linux-builder.sh. The machine brings Git Bash, 7-Zip, rustup and Microsoft's compiler; that one has the version of the day.
set -euo pipefail

NODE_VERSION=22.23.1
NODE_SHA256=7df0bc9375723f4a86b3aa1b7cc73342423d9677a8df4538aca31a049e309c29
RUST_VERSION=1.99.1
TAURI_CLI_VERSION=2.12.4

[ -n "${GITHUB_PATH:-}" ] || { echo "This changes the machine's tools; run it on a GitHub machine." >&2; exit 1; }

tools="$(cygpath -u "$RUNNER_TEMP")/build-tools"
mkdir "$tools"
curl -fsSL --proto '=https' --retry 5 -o "$tools/node.zip" "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-win-x64.zip"
echo "$NODE_SHA256  $tools/node.zip" | sha256sum --check --quiet --strict
7z x -y -bso0 -o"$(cygpath -m "$tools")" "$(cygpath -m "$tools/node.zip")"
cygpath -w "$tools/node-v$NODE_VERSION-win-x64" >>"$GITHUB_PATH"

rustup toolchain install "$RUST_VERSION" --profile minimal --no-self-update
echo "RUSTUP_TOOLCHAIN=$RUST_VERSION" >>"$GITHUB_ENV"
RUSTUP_TOOLCHAIN="$RUST_VERSION" cargo install tauri-cli --locked --version "=$TAURI_CLI_VERSION"
