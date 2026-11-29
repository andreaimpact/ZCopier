#!/usr/bin/env bash
# Checks upstream BetterCopy for new engine commits and, when there are some,
# bumps the pinned revision of better_copy_core, adds a changelog line and
# writes a pull request description.
#
# Used by .github/workflows/bettercopy-sync.yml; it also runs locally:
#   scripts/bettercopy-sync.sh [upstream-ref]     (default: upstream default branch)
#
# Outputs (also appended to $GITHUB_OUTPUT when set):
#   changed=true|false          new upstream commits under better_copy_core/
#   old_rev, new_rev            pinned revision before and after
#   engine_changed=true|false   upstream engine.rs changed (Zcopier's fork needs porting)
# The pull request description is written to $SYNC_BODY (default: target/bettercopy-sync.md).
set -euo pipefail

UPSTREAM_URL="https://github.com/articulite/BetterCopy"
UPSTREAM_WEB="https://github.com/articulite/BetterCopy"
MANIFEST="crates/zcopier_core/Cargo.toml"
CHANGELOG="CHANGELOG.md"
CORE_DIR="better_copy_core"
REF="${1:-HEAD}"
BODY="${SYNC_BODY:-target/bettercopy-sync.md}"

cd "$(dirname "$0")/.."

out() {
  echo "$1=$2"
  if [ -n "${GITHUB_OUTPUT:-}" ]; then echo "$1=$2" >>"$GITHUB_OUTPUT"; fi
}

old_rev=$(sed -n 's/^better_copy_core = {.*rev = "\([0-9a-f]\{40\}\)".*/\1/p' "$MANIFEST")
if [ -z "$old_rev" ]; then
  echo "better_copy_core revision not found in $MANIFEST" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git clone --quiet --filter=blob:none "$UPSTREAM_URL" "$work/up"
up() { git -C "$work/up" "$@"; }
new_rev=$(up rev-parse "$REF^{commit}")

out old_rev "$old_rev"
out new_rev "$new_rev"

if ! up merge-base --is-ancestor "$old_rev" "$new_rev"; then
  echo "The pinned revision $old_rev is not an ancestor of $new_rev (upstream history rewritten?)" >&2
  exit 1
fi

core_commits=$(up log --format='%h' "$old_rev..$new_rev" -- "$CORE_DIR" | wc -l)
if [ "$core_commits" -eq 0 ]; then
  echo "No new upstream engine commits ($(up rev-list --count "$old_rev..$new_rev") commits in total, none in $CORE_DIR/)."
  out changed false
  out engine_changed false
  exit 0
fi
out changed true

short_old=${old_rev:0:7}
short_new=${new_rev:0:7}

# Bump the pin, the lock file and the changelog.
sed -i.bak "s/rev = \"$old_rev\"/rev = \"$new_rev\"/" "$MANIFEST" && rm -f "$MANIFEST.bak"
cargo update --quiet -p better_copy_core
entry="- Changed: BetterCopy engine updated to [\`$short_new\`]($UPSTREAM_WEB/compare/$old_rev...$new_rev) ($core_commits upstream engine commits)."
awk -v entry="$entry" '
  { print }
  !done && /^## \[Unreleased\]/ { getline; if ($0 != "") { print ""; print entry; print $0 } else { print ""; print entry } ; done = 1 }
' "$CHANGELOG" >"$CHANGELOG.new" && mv "$CHANGELOG.new" "$CHANGELOG"

engine_changed=false
if [ -n "$(up diff --name-only "$old_rev" "$new_rev" -- "$CORE_DIR/src/engine.rs")" ]; then
  engine_changed=true
fi
out engine_changed "$engine_changed"

mkdir -p "$(dirname "$BODY")"
{
  echo "Automatic update of the BetterCopy engine from \`$short_old\` to \`$short_new\`"
  echo "([upstream comparison]($UPSTREAM_WEB/compare/$old_rev...$new_rev))."
  echo
  tags=$(up tag --merged "$new_rev" --no-merged "$old_rev" 2>/dev/null || true)
  if [ -n "$tags" ]; then
    echo "New upstream releases: $(echo "$tags" | sed 's/.*/`&`/' | paste -sd, - | sed 's/,/, /g')."
    echo
  fi
  echo "## Engine commits ($core_commits)"
  echo
  up log --format="- [\`%h\`]($UPSTREAM_WEB/commit/%H) %s (%ad)" --date=short "$old_rev..$new_rev" -- "$CORE_DIR"
  echo
  echo "## Files changed in \`$CORE_DIR/\`"
  echo
  echo "| File | Lines | What it means for Zcopier |"
  echo "| --- | --- | --- |"
  up diff --numstat "$old_rev" "$new_rev" -- "$CORE_DIR" | while read -r add del file; do
    case "$file" in
      */src/walker.rs | */src/profiler.rs) what="used as is: comes with this update" ;;
      */src/engine.rs) what="**port by hand** into \`crates/zcopier_core/src/engine.rs\` (rewritten engine with pause, conflict rules and queue)" ;;
      */src/trigger.rs | */src/trigger_test.rs) what="not used (Zcopier integrates through its Explorer DLL), for information only" ;;
      */Cargo.toml) what="engine dependencies: check that the \`windows\` crate version stays aligned" ;;
      *) what="to review" ;;
    esac
    echo "| \`${file#"$CORE_DIR"/}\` | +$add −$del | $what |"
  done
  echo
  if [ "$engine_changed" = true ]; then
    echo "## Before merging"
    echo
    echo "- [ ] Port the \`engine.rs\` changes below that Zcopier needs into \`crates/zcopier_core/src/engine.rs\`,"
    echo "      or explain here why they are not needed."
    echo "- [ ] If the port changes how copies behave, relabel this pull request \`release:minor\`."
    echo
    echo "<details><summary>Upstream diff of <code>engine.rs</code></summary>"
    echo
    echo '```diff'
    up diff "$old_rev" "$new_rev" -- "$CORE_DIR/src/engine.rs" | head -c 45000 || true
    echo '```'
    echo
    echo "</details>"
  else
    echo "No changes to \`engine.rs\`: with green Windows CI this update can be merged as is."
  fi
  echo
  echo "Merging publishes a patch release (label \`release:patch\`; see RELEASING.md)."
  echo "The Windows CI (build, engine tests on NTFS, COM test, installer) runs on this branch:"
  echo "its result is in the pull request checks."
} >"$BODY"
echo "Pull request description written to $BODY"
