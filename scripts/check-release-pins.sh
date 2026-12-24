#!/usr/bin/env bash
# Fails unless a release is made of one state: the app's version (and the tag it is built for), the core's tag in Cargo.toml, the
# commit in Cargo.lock, and the page, which comes from the core's repo. Leaves that checkout in .main-repo/ for the build.
# Usage: scripts/check-release-pins.sh [version tag this build is for]
set -euo pipefail

wrong() { echo "Not a release state: $1" >&2; exit 1; }

[ -z "${LECTRICE_MAIN_DIR:-}" ] || wrong "LECTRICE_MAIN_DIR replaces the pinned main repo"
cd "$(dirname "$0")/.."
[ ! -e .cargo/config.toml ] || wrong ".cargo/config.toml replaces the pinned core"

workspace_version() { sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$1"; }
json_version() { node -p 'JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8")).version' "$1"; }

version="$(workspace_version Cargo.toml)"
bundle_version="$(json_version src-tauri/tauri.conf.json)"
[ "$version" = "$bundle_version" ] || wrong "Cargo.toml says $version, tauri.conf.json $bundle_version"
[ -z "${1:-}" ] || [ "$1" = "v$version" ] || wrong "the tag is $1, the app's version $version"

# Brings ROOT, REPO_URL, MAIN and `pin` (the commit in Cargo.lock), with the main repo checked out there.
. scripts/main-repo.sh

core_tags="$(grep -F "git = \"$REPO_URL\"" Cargo.toml | sed 's/.*tag = "\([^"]*\)".*/\1/' | sort -u)"
[[ "$core_tags" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || wrong "Cargo.toml must pin every core crate to one version tag, it has: $core_tags"
core_version="${core_tags#v}"

locked_sources="$(grep '^source = "git+' Cargo.lock | sort -u)"
[ "$locked_sources" = "source = \"git+$REPO_URL?tag=$core_tags#$pin\"" ] || wrong "Cargo.lock doesn't take the core from $core_tags: $locked_sources"
# In Cargo.lock's blocks of one package each.
others="$(awk -v RS= -v version="$core_version" '
  /name = "lectrice-/ && !/name = "lectrice-desktop/ && (!/\nsource = "git\+/ || index($0, "\nversion = \"" version "\"\n") == 0) { print $4 }' Cargo.lock)"
[ -z "$others" ] || wrong "Cargo.lock has core crates that aren't version $core_version from its repo: $others"

tagged="$(git -C "$MAIN" rev-parse --verify --quiet "refs/tags/$core_tags^{commit}")" || wrong "the main repo has no tag $core_tags"
[ "$tagged" = "$pin" ] || wrong "the main repo's $core_tags is commit $tagged, Cargo.lock has $pin"
[ "$(git -C "$MAIN" rev-parse HEAD)" = "$pin" ] || wrong "$MAIN isn't at $pin"
[ -z "$(git -C "$MAIN" status --porcelain)" ] || wrong "$MAIN has changed files"
page_version="$(json_version "$MAIN/frontend/package.json")"
[ "$page_version" = "$core_version" ] || wrong "the page says $page_version, the core's tag $core_tags"
[ "$(workspace_version "$MAIN/backend/Cargo.toml")" = "$core_version" ] || wrong "the core at $core_tags has another version inside"

echo "Lectrice $version with core and page $core_tags ($pin)"
