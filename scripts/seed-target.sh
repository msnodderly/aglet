#!/usr/bin/env bash
# Give a new worktree the main checkout's compiled dependencies, so the first
# build compiles only the aglet crates. Run it inside the new worktree.
#
# The copy shares disk blocks with the original (btrfs, xfs or APFS), so it is
# quick and takes no space until files change. It fails where that isn't possible.
set -euo pipefail

here=$(git rev-parse --show-toplevel)
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
from=$main/target to=$here/target

die() { echo "seed-target: $*" >&2; exit 1; }
[ "$here" != "$main" ] || die "this is the main checkout. Run it in a worktree"
[ ! -e "$to" ] || die "$to already exists"
[ -d "$from/debug" ] || die "$from has no debug build. Run 'cargo test --workspace --no-run' in $main first"

case $(uname) in
  Darwin) clone=(cp -Rpc) ;;
  *) clone=(cp -a --reflink=always) ;;
esac

# Cargo holds these while it builds. Holding them here keeps a build from
# starting halfway through the copy. Refuse, not wait: cargo takes several.
if command -v flock >/dev/null; then
  for lock in "$from"/debug/.cargo*-lock; do
    [ -e "$lock" ] || continue
    exec {held}<"$lock"
    flock -n "$held" || die "cargo is building in $main. Try again when it is done"
  done
else
  echo "seed-target: no flock here, so make sure nothing is building in $main" >&2
fi

partial=$here/target.partial
trap 'rm -rf "$partial"' EXIT
mkdir -p "$partial"
"${clone[@]}" "$from/debug" "$partial/debug"
[ ! -e "$from/.rustc_info.json" ] || cp -p "$from/.rustc_info.json" "$partial/"

# Cargo tells whether a crate is up to date by file times, and the main checkout
# may have been built after this worktree was made. Without its records, cargo
# has to compile the aglet crates from the source that is here. Newer cargo
# versions keep the records in build/, older ones in .fingerprint/.
rm -rf "$partial"/debug/{.fingerprint,build}/aglet-*

mv "$partial" "$to"
echo "seed-target: copied compiled dependencies from $from"
