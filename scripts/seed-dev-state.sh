#!/usr/bin/env bash
# Creates a fresh local homelab-state Git repository from the golden fixtures.
#
# Usage: scripts/seed-dev-state.sh [--force] [TARGET_DIR]
#
#   TARGET_DIR  defaults to ./dev-state in the repository root
#   --force     replace TARGET_DIR if it was created by this script
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
marker=".homelab-dev-state"
force=false
target=""

for arg in "$@"; do
  case "$arg" in
    --force) force=true ;;
    -h | --help)
      sed -n '2,7s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    -*)
      echo "error: unknown option $arg" >&2
      exit 2
      ;;
    *)
      if [[ -n "$target" ]]; then
        echo "error: only one target directory can be given" >&2
        exit 2
      fi
      target="$arg"
      ;;
  esac
done
target="${target:-$root/dev-state}"

if [[ -e "$target" ]] && { [[ ! -d "$target" ]] || [[ -n "$(ls -A -- "$target")" ]]; }; then
  if [[ "$force" != true ]]; then
    echo "error: $target already exists; use --force to replace it" >&2
    exit 1
  fi
  # Never delete a directory this script did not make, such as a real clone.
  if [[ ! -f "$target/.git/$marker" ]]; then
    echo "error: $target was not created by this script; remove it yourself" >&2
    exit 1
  fi
  rm -rf -- "$target"
fi

# Set when run from a Git hook; would point git at the wrong repository.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE

mkdir -p -- "$target/data"
cp -- "$root"/fixtures/valid/data/{system,access,settings,apps,projects}.json "$target/data/"
printf '%s\n' '.homelab-state.lock' '.dev-secrets.json' >"$target/.gitignore"

git -C "$target" init --quiet --initial-branch=main
touch -- "$target/.git/$marker"
git -C "$target" add -- .gitignore data
git -C "$target" \
  -c user.name="Dev Seed" -c user.email="dev-seed@localhost" -c commit.gpgSign=false \
  commit --quiet --message "Seed development state from fixtures/valid"

target="$(cd -- "$target" && pwd)"
echo "Seeded $target"
echo "Use it with: export STATE_REPO_PATH='$target' GIT_AUTO_PUSH=false"
