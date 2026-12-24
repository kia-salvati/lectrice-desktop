#!/usr/bin/env bash
# Fails when a program or library needs one that is neither in the unpacked AppImage nor on this system. The start test can't see that
# for what is loaded later, like the sound plugins.
# Usage: scripts/missing-libraries.sh <file or folder>...
set -euo pipefail
missing=0
for path in "$@"; do
  while IFS= read -r -d '' file; do
    [ "$(head -c 4 "$file" | tr -d '\0')" = $'\x7fELF' ] || continue
    if lines="$(LD_LIBRARY_PATH="$path/usr/lib" ldd "$file" 2>&1 | grep 'not found')"; then
      echo "$file:" >&2
      echo "$lines" >&2
      missing=1
    fi
  done < <(find "$path" -type f -print0)
done
[ "$missing" = 0 ] || exit 1
echo "Every library is there: $*"
