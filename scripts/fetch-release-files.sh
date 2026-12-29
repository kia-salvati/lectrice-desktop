#!/usr/bin/env bash
# Fetches the files that GitHub built for a release, for Linux or for Windows, and says where they come from. It takes them only when the run
# belongs to this repo's own workflow and was green, built the commit that is checked out here and is on GitHub's main, and when the download
# is what GitHub stored. These are the files to test and then to publish; no others are.
# Usage: scripts/fetch-release-files.sh <run id> <new folder for the files>
# Needs gh (logged in), node and unzip.
set -euo pipefail

REPO=kia-salvati/lectrice-desktop
DOWNLOAD_TRIES=5

[ "$#" = 2 ] || { echo "usage: $0 <run id> <new folder>" >&2; exit 2; }
run="$1"
out="$(realpath -m "$2")"
wrong() { echo "NOT FOR A RELEASE: $1" >&2; exit 1; }
[[ "$run" =~ ^[0-9]+$ ]] || wrong "$run is no run id"
[ ! -e "$out" ] || wrong "$out is there already"
cd "$(dirname "$0")/.."

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
of_json() { node -e 'const [text, ...path] = process.argv.slice(1); let value = JSON.parse(text); for (const key of path) value = value?.[key]; console.log(value ?? "")' "$@"; }

# 1. The run.
info="$(gh api "repos/$REPO/actions/runs/$run")"
version="$(node -p 'JSON.parse(require("node:fs").readFileSync("src-tauri/tauri.conf.json", "utf8")).version')"
workflow="$(of_json "$info" path)"
case "$workflow" in
  .github/workflows/linux-release.yml)
    artifact=lectrice-linux-x64
    files=("Lectrice_${version}_amd64.AppImage" "Lectrice_${version}_amd64.deb" "Lectrice-$version-1.x86_64.rpm") ;;
  .github/workflows/windows-release.yml)
    artifact=lectrice-windows-x64
    files=("Lectrice_${version}_x64-setup.exe") ;;
  *) wrong "run $run belongs to $workflow" ;;
esac
[ "$(of_json "$info" head_repository full_name)" = "$REPO" ] || wrong "run $run built the code of $(of_json "$info" head_repository full_name)"
[ "$(of_json "$info" conclusion)" = success ] || wrong "run $run isn't green: $(of_json "$info" status) $(of_json "$info" conclusion)"
commit="$(git rev-parse HEAD)"
[ "$(of_json "$info" head_sha)" = "$commit" ] || wrong "run $run built $(of_json "$info" head_sha), here is $commit"
[ -z "$(git status --porcelain --untracked-files=no)" ] || wrong "files here are changed"
git fetch --quiet origin
git merge-base --is-ancestor "$commit" origin/main || wrong "$commit isn't on GitHub's main"

# 2. The download is what the run stored.
artifacts="$(gh api "repos/$REPO/actions/runs/$run/artifacts?name=$artifact")"
[ "$(of_json "$artifacts" total_count)" = 1 ] || wrong "run $run has $(of_json "$artifacts" total_count) artifacts named $artifact"
digest="$(of_json "$artifacts" artifacts 0 digest)"
[[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || wrong "GitHub names no checksum for the artifact"
for ((try = 1; try <= DOWNLOAD_TRIES; try++)); do
  if gh api "repos/$REPO/actions/artifacts/$(of_json "$artifacts" artifacts 0 id)/zip" >"$work/artifact.zip"; then break; fi
  [ "$try" -lt "$DOWNLOAD_TRIES" ] || wrong "the artifact can't be downloaded"
  sleep 5
done
echo "${digest#sha256:}  $work/artifact.zip" | sha256sum --check --quiet --strict || wrong "the download isn't what GitHub stored"
[ "$(unzip -Z1 "$work/artifact.zip" | sort)" = "$(printf '%s\n' "${files[@]}" SHA256SUMS | sort)" ] || wrong "the artifact holds other files than ${files[*]} and SHA256SUMS"
mkdir "$work/files"
unzip -q "$work/artifact.zip" -d "$work/files"

# 3. Each file is in the run's own list, and nothing else is.
[ "$(sed 's/^[0-9a-f]\{64\}  //' "$work/files/SHA256SUMS" | sort)" = "$(printf '%s\n' "${files[@]}" | sort)" ] || wrong "SHA256SUMS lists other files than ${files[*]}"
(cd "$work/files" && sha256sum --check --quiet --strict SHA256SUMS) || wrong "SHA256SUMS doesn't match"

mkdir -p "$(dirname "$out")"
cp -r "$work/files" "$out"
echo "For the release of $version, in $out:"
echo "  built by https://github.com/$REPO/actions/runs/$run from commit $commit"
sed 's/^/  /' "$out/SHA256SUMS"
