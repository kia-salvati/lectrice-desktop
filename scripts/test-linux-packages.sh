#!/usr/bin/env bash
# Tries the packages on the system it runs on: starts the AppImage with only what every desktop has, then installs the .deb or .rpm
# with its own dependencies and starts that. At last both have to get on with the system's ffmpeg and read the book aloud. It installs
# packages as root, so it runs only in a container.
# Usage: scripts/test-linux-packages.sh <folder with the packages> <folder of scripts/fetch-voice.sh>
set -euo pipefail

[ -f /.dockerenv ] || [ -f /run/.containerenv ] || { echo "This installs packages; run it in a container." >&2; exit 1; }
folder="$(realpath "$1")"
voice="$(realpath "$2")"
scripts="$(cd "$(dirname "$0")" && pwd)"
. /etc/os-release
echo "== $PRETTY_NAME, $(getconf GNU_LIBC_VERSION)"

# The libraries an AppImage leaves to the system (linuxdeploy's exclude list), a virtual display and a bus. And two things a bare container
# lacks while every usual desktop has them: OpenGL ES, which the web engine loads while it runs (so no program names it), and CA certificates.
if command -v apt-get >/dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -q
  apt-get install -qy --no-install-recommends xvfb dbus ca-certificates fonts-dejavu-core libasound2-plugins libcom-err2 libdrm2 libegl1 libgles2 libexpat1 \
    libfontconfig1 libfreetype6 libfribidi0 libgbm1 libgl1 libglx-mesa0 libegl-mesa0 libgmp10 libgpg-error0 libharfbuzz0b libpipewire-0.3-0 \
    libstdc++6 libwayland-client0 libx11-6 libx11-xcb1 libxcb1 zlib1g
  install_package() { apt-get install -qy --no-install-recommends "$folder"/*.deb; }
  install_ffmpeg() { apt-get install -qy --no-install-recommends ffmpeg; }
  install_sound() { apt-get install -qy --no-install-recommends pulseaudio pulseaudio-utils xdotool; }
else
  dnf install -qy --setopt=install_weak_deps=False xorg-x11-server-Xvfb dbus-daemon dejavu-sans-fonts util-linux-core findutils alsa-lib expat \
    fontconfig freetype fribidi gmp harfbuzz libX11 libX11-xcb libcom_err libdrm libglvnd-egl libglvnd-gles libglvnd-glx libgpg-error libstdc++ \
    libwayland-client libxcb mesa-dri-drivers mesa-libEGL mesa-libGL mesa-libgbm pipewire-libs zlib-ng-compat
  install_package() { dnf install -qy --setopt=install_weak_deps=False "$folder"/*.rpm; }
  install_ffmpeg() { dnf install -qy --setopt=install_weak_deps=False ffmpeg-free; }
  # Fedora's usual sound server is PipeWire, which PulseAudio replaces here.
  install_sound() { dnf install -qy --setopt=install_weak_deps=False --allowerasing pulseaudio pulseaudio-utils xdotool; }
fi

appimage=("$folder"/*.AppImage)
work="$(mktemp -d)"
(cd "$work" && "${appimage[0]}" --appimage-extract >/dev/null)
"$scripts/missing-libraries.sh" "$work/squashfs-root"
rm -rf "$work"
"$scripts/smoke-test.sh" "${appimage[0]}"

install_package
"$scripts/missing-libraries.sh" /usr/bin/lectrice /usr/bin/lectrice-pdf-worker /usr/bin/lectrice-voice /usr/lib/Lectrice/native
"$scripts/smoke-test.sh" /usr/bin/lectrice

# Lectrice looks at its start whether ffmpeg runs and can make an audiobook.
install_ffmpeg
install_sound
for program in "${appimage[0]}" /usr/bin/lectrice; do MUST_LOG="Audio exporter ready" VOICE="$voice" "$scripts/smoke-test.sh" "$program"; done
