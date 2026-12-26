#!/usr/bin/env bash
# Makes a fresh Fedora 44 container ready for native/ffmpeg/build-windows.sh, with exactly the compiler that made the ffmpeg.exe pinned
# in native/SHA256SUMS. Another version of it gives another file. Fedora's mirrors keep only the newest gcc, so that comes from Fedora's
# build archive, whose files carry no signature. Their checksums were taken from files whose content is that of the signed packages.
set -euo pipefail

GCC_VERSION=16.2.1-1.fc44
GCC_ARCHIVE=https://kojipkgs.fedoraproject.org/packages/mingw-gcc/16.2.1/1.fc44/x86_64
GCC_SHA256="\
e70051ff38ca440b8aa4601407b9e0b9ef73d1f55b72288ef9cfd4945e601ad8  mingw64-gcc-$GCC_VERSION.x86_64.rpm
977d2a1ca0ea8363509fd1988be1f40c1ec5d6808c163c1f9ca8d53c3855a2a8  mingw64-cpp-$GCC_VERSION.x86_64.rpm
4ff36de3a5a0ccd2f6c64d5b04bcbc9d9486b1be51f3d64dc930127b2ee7d063  mingw64-libgcc-$GCC_VERSION.x86_64.rpm"
MINGW_VERSION=13.0.0-3.fc44
BINUTILS_VERSION=2.46.0-1.fc44

[ -f /.dockerenv ] || [ -f /run/.containerenv ] || { echo "This installs packages; run it in a container." >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
while read -r _ package; do curl -fsSL --proto '=https' --retry 5 -O "$GCC_ARCHIVE/$package"; done <<<"$GCC_SHA256"
sha256sum --check --quiet --strict <<<"$GCC_SHA256"

mingw=()
for package in crt headers winpthreads winpthreads-static; do mingw+=("mingw64-$package-$MINGW_VERSION"); done
dnf install -qy --setopt=install_weak_deps=False "${mingw[@]}" "mingw64-binutils-$BINUTILS_VERSION" ./*.rpm \
  gcc make diffutils gnupg2 xz tar findutils >/dev/null
x86_64-w64-mingw32-gcc --version | head -n 1
