#!/usr/bin/env bash
# Checks upstream BetterCopy for new engine commits and, when there are some,
# bumps the pinned revision of better_copy_core and writes a PR description.
#
# Used by .github/workflows/bettercopy-sync.yml; it also runs locally:
#   scripts/bettercopy-sync.sh [upstream-ref]     (default: upstream default branch)
#
# Outputs (also appended to $GITHUB_OUTPUT when set):
#   changed=true|false   new upstream commits under better_copy_core/
#   old_rev, new_rev     pinned revision before and after
#   engine_changed=true|false   upstream engine.rs changed (Zcopier's fork needs porting)
# The PR description is written to $SYNC_BODY (default: target/bettercopy-sync.md).
set -euo pipefail

UPSTREAM_URL="https://github.com/articulite/BetterCopy"
UPSTREAM_WEB="https://github.com/articulite/BetterCopy"
MANIFEST="crates/zcopier_core/Cargo.toml"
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
  echo "Revisione di better_copy_core non trovata in $MANIFEST" >&2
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
  echo "La revisione fissata $old_rev non è un antenato di $new_rev (storia riscritta a monte?)" >&2
  exit 1
fi

core_commits=$(up log --format='%h' "$old_rev..$new_rev" -- "$CORE_DIR" | wc -l)
if [ "$core_commits" -eq 0 ]; then
  echo "Nessun commit nuovo del motore a monte ($(up rev-list --count "$old_rev..$new_rev") commit in tutto, nessuno in $CORE_DIR/)."
  out changed false
  out engine_changed false
  exit 0
fi
out changed true

# Bump the pin and the lock file.
sed -i.bak "s/rev = \"$old_rev\"/rev = \"$new_rev\"/" "$MANIFEST" && rm -f "$MANIFEST.bak"
cargo update --quiet -p better_copy_core

engine_changed=false
if [ -n "$(up diff --name-only "$old_rev" "$new_rev" -- "$CORE_DIR/src/engine.rs")" ]; then
  engine_changed=true
fi
out engine_changed "$engine_changed"

short_old=${old_rev:0:7}
short_new=${new_rev:0:7}
mkdir -p "$(dirname "$BODY")"
{
  echo "Aggiornamento automatico del motore BetterCopy da \`$short_old\` a \`$short_new\`"
  echo "([confronto a monte]($UPSTREAM_WEB/compare/$old_rev...$new_rev))."
  echo
  tags=$(up tag --merged "$new_rev" --no-merged "$old_rev" 2>/dev/null || true)
  if [ -n "$tags" ]; then
    echo "Nuove release a monte: $(echo "$tags" | sed 's/.*/`&`/' | paste -sd, - | sed 's/,/, /g')."
    echo
  fi
  echo "## Commit del motore ($core_commits)"
  echo
  up log --format="- [\`%h\`]($UPSTREAM_WEB/commit/%H) %s (%ad)" --date=short "$old_rev..$new_rev" -- "$CORE_DIR"
  echo
  echo "## File cambiati in \`$CORE_DIR/\`"
  echo
  echo "| File | Righe | Cosa succede in Zcopier |"
  echo "| --- | --- | --- |"
  up diff --numstat "$old_rev" "$new_rev" -- "$CORE_DIR" | while read -r add del file; do
    case "$file" in
      */src/walker.rs | */src/profiler.rs) what="usato così com'è: arriva con questo aggiornamento" ;;
      */src/engine.rs) what="**da portare a mano** in \`crates/zcopier_core/src/engine.rs\` (motore riscritto con pausa, conflitti e coda)" ;;
      */src/trigger.rs | */src/trigger_test.rs) what="non usato (Zcopier si integra con la DLL di Esplora risorse), solo per informazione" ;;
      */Cargo.toml) what="dipendenze del motore: controllare che la versione del crate \`windows\` resti allineata" ;;
      *) what="da valutare" ;;
    esac
    echo "| \`${file#"$CORE_DIR"/}\` | +$add −$del | $what |"
  done
  echo
  if [ "$engine_changed" = true ]; then
    echo "## Da fare prima di unire"
    echo
    echo "- [ ] Portare in \`crates/zcopier_core/src/engine.rs\` le modifiche di \`engine.rs\` qui sotto che servono a Zcopier,"
    echo "      oppure scrivere qui perché non servono."
    echo
    echo "<details><summary>Diff a monte di <code>engine.rs</code></summary>"
    echo
    echo '```diff'
    up diff "$old_rev" "$new_rev" -- "$CORE_DIR/src/engine.rs" | head -c 45000 || true
    echo '```'
    echo
    echo "</details>"
  else
    echo "Nessuna modifica a \`engine.rs\`: se la CI Windows è verde l'aggiornamento si può unire così com'è."
  fi
  echo
  echo "La CI Windows (build, test del motore su NTFS, test COM e installer) gira su questo branch:"
  echo "il risultato è nei controlli della PR."
} >"$BODY"
echo "Descrizione della PR scritta in $BODY"
