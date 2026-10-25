# Sourced by the build scripts: downloads the FFmpeg release (official ffmpeg.org only), checks it against
# native/SHA256SUMS and the release key's GPG signature, and unpacks it into $BUILD_DIR/src.
# Expects FFMPEG_DIR (native/ffmpeg) to be set.

NATIVE_DIR="$(cd "$FFMPEG_DIR/.." && pwd)"
DOWNLOADS_DIR="$NATIVE_DIR/downloads"
BUILD_DIR="$FFMPEG_DIR/build"
# shellcheck source=VERSION
. "$FFMPEG_DIR/VERSION"
TARBALL="ffmpeg-$FFMPEG_VERSION.tar.xz"
SOURCE_DIR="$BUILD_DIR/src/ffmpeg-$FFMPEG_VERSION"

fetch() {
  local url="$1" name="$2"
  [ -f "$DOWNLOADS_DIR/$name" ] || curl -fsSL --retry 3 -o "$DOWNLOADS_DIR/$name" "$url"
}

verify_pinned() {
  local name="$1" line
  line="$(grep -F "  downloads/$name" "$NATIVE_DIR/SHA256SUMS")" || { echo "not pinned in SHA256SUMS: $name" >&2; exit 1; }
  (cd "$NATIVE_DIR" && printf '%s\n' "$line" | sha256sum --check --quiet --strict)
}

verify_signature() (
  keyring="$(mktemp -d)"
  trap 'rm -rf "$keyring"' EXIT
  GNUPGHOME="$keyring" gpg --batch --quiet --import "$DOWNLOADS_DIR/ffmpeg-devel.asc"
  GNUPGHOME="$keyring" gpg --batch --status-fd 1 --verify "$DOWNLOADS_DIR/$TARBALL.asc" "$DOWNLOADS_DIR/$TARBALL" 2>/dev/null \
    | grep "^\[GNUPG:\] VALIDSIG $FFMPEG_KEY_FINGERPRINT " >/dev/null \
    || { echo "bad or missing signature by $FFMPEG_KEY_FINGERPRINT on $TARBALL" >&2; exit 1; }
)

prepare_source() {
  mkdir -p "$DOWNLOADS_DIR" "$BUILD_DIR/src"
  fetch "$FFMPEG_URL" "$TARBALL"
  fetch "$FFMPEG_SIGNATURE_URL" "$TARBALL.asc"
  fetch "$FFMPEG_KEY_URL" ffmpeg-devel.asc
  verify_pinned "$TARBALL"
  verify_pinned "$TARBALL.asc"
  verify_pinned ffmpeg-devel.asc
  verify_signature
  [ -d "$SOURCE_DIR" ] || tar -xJf "$DOWNLOADS_DIR/$TARBALL" -C "$BUILD_DIR/src"
}

shared_flags() {
  grep -v -e '^#' -e '^[[:space:]]*$' "$FFMPEG_DIR/configure-flags.txt"
}
