#!/usr/bin/env bash
# Looks into the built .deb, .rpm and .AppImage: every program and library runs with the glibc we promise, the .deb and .rpm ask for
# it, and the PDF worker and the voice program are of the app's version. Needs node, objdump, ar, rpm2cpio and cpio.
# Usage: scripts/check-linux-packages.sh <folder with one file of each kind> <version> [highest glibc]
set -euo pipefail

folder="$(realpath "$1")"
version="$2"
highest_glibc="${3:-2.35}"
scripts="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

wrong() { echo "$1" >&2; exit 1; }
only() {
  local files=("$folder"/*"$1")
  [ "${#files[@]}" = 1 ] && [ -f "${files[0]}" ] || wrong "there must be one $1 file in $folder"
  echo "${files[0]}"
}
deb="$(only .deb)"
rpm="$(only .rpm)"
appimage="$(only .AppImage)"

mkdir "$work/deb" "$work/deb-control" "$work/rpm" "$work/appimage"
ar p "$deb" data.tar.gz | tar -xz -C "$work/deb"
ar p "$deb" control.tar.gz | tar -xz -C "$work/deb-control"
# Ubuntu 22.04's rpm2cpio ends with 1 for every .rpm of Tauri: the size of the content isn't noted in them. So its answer doesn't count;
# what came out is compared with the .rpm's own checksums.
rpm2cpio "$rpm" >"$work/rpm.cpio" || true
(cd "$work/rpm" && cpio -idm --quiet <"$work/rpm.cpio")
rpm -qp --queryformat '[%{FILEDIGESTS}  .%{FILENAMES}\n]' "$rpm" 2>/dev/null | grep -E '^[0-9a-f]{64}  ' >"$work/rpm.sha256"
(cd "$work/rpm" && sha256sum --check --quiet --strict "$work/rpm.sha256") || wrong "the .rpm's content doesn't match its checksums"
chmod +x "$appimage"
(cd "$work/appimage" && "$appimage" --appimage-extract >/dev/null)

for content in "$work/deb" "$work/rpm" "$work/appimage/squashfs-root"; do
  for program in lectrice lectrice-pdf-worker lectrice-voice; do [ -x "$content/usr/bin/$program" ] || wrong "$program is missing in $content"; done
  [ -f "$content/usr/lib/Lectrice/native/libpdfium.so" ] || wrong "PDFium is missing in $content"
done
node "$scripts/linux-needs.mjs" check "$highest_glibc" "$work/deb" "$work/rpm" "$work/appimage" "$appimage"

for content in "$work/deb" "$work/rpm" "$work/appimage/squashfs-root"; do
  for program in lectrice-pdf-worker lectrice-voice; do
    its_version="$("$content/usr/bin/$program" --version)"
    [ "$its_version" = "$version" ] || wrong "$program in $content is version $its_version, not $version"
  done
done
grep -Eq '^Depends: .*libc6 \(>= [0-9.]+\)' "$work/deb-control/control" || wrong "the .deb doesn't say which glibc it needs"
grep -Fxq "Version: $version" "$work/deb-control/control" || wrong "the .deb isn't version $version"
rpm -qp --requires "$rpm" 2>/dev/null | grep -Eq '^libc\.so\.6\(GLIBC_[0-9.]+\)\(64bit\)$' || wrong "the .rpm doesn't say which glibc it needs"
[ "$(rpm -qp --queryformat '%{VERSION}' "$rpm" 2>/dev/null)" = "$version" ] || wrong "the .rpm isn't version $version"
echo "The packages are version $version and run from glibc $highest_glibc on"
