#!/usr/bin/env bash
# Puts the voice model the app offers first into a folder, the way Lectrice keeps it, for tests that need the voice. The address and the
# checksum are those of the app's own list.
# Usage: scripts/fetch-voice.sh <new folder> [the archive, when it is here already]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
folder="$1"
of_voice() { node -p 'JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8")).bundles[0][process.argv[2]]' "$ROOT/crates/lectrice-desktop-infra/src/models/manifest.json" "$1"; }

mkdir "$folder"
archive="${2:-$folder/$(of_voice archiveName)}"
[ -n "${2:-}" ] || curl -fsSL --proto '=https' --retry 3 -o "$archive" "$(of_voice url)"
echo "$(of_voice archiveSha256)  $archive" | sha256sum --check --quiet --strict
tar -xjf "$archive" -C "$folder"
[ -n "${2:-}" ] || rm "$archive"

id="$(of_voice id)"
mv "$folder/$(of_voice archiveRoot)" "$folder/$id"
printf '{ "bundleId": "%s", "variant": "%s", "source": "import", "installedAtUnix": 0 }\n' "$id" "$(of_voice variant)" >"$folder/$id/installed.json"
printf '{ "activeBundle": "%s", "setupDismissed": true, "interruptedLoads": 0 }\n' "$id" >"$folder/prefs.json"
echo "Voice $id in $folder"
