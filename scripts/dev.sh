#!/usr/bin/env bash
# Builds and runs all four apps against a local state repository.
#
# Usage: scripts/dev.sh
#
#   presence   http://127.0.0.1:3001
#   settings   http://localhost:3000
#   app-store  http://localhost:3002
#   projects   http://localhost:3003
#
# Each app gets the values of its .env.example, and on top of those the ones of
# its own .env, if there is one: .env for presence and settings,
# apps/app-store/.env and apps/projects/.env for the other two.
#
# Creates ./dev-state and builds the frontends the first time. Run
# `npm run build` yourself after changing a frontend. Ctrl+C stops everything.
set -euo pipefail

case "${1:-}" in
  "") ;;
  -h | --help)
    sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//p}' "${BASH_SOURCE[0]}"
    exit 0
    ;;
  *)
    echo "error: unknown argument $1" >&2
    exit 2
    ;;
esac

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

for tool in cargo git npm openssl; do
  if ! command -v "$tool" >/dev/null; then
    echo "error: $tool is not installed" >&2
    exit 1
  fi
done

if [[ ! -e dev-state ]]; then
  scripts/seed-dev-state.sh
fi
for app in settings app-store projects; do
  if [[ ! -f "apps/$app/public/build/manifest.json" ]]; then
    echo "Building the frontend of $app"
    (cd "apps/$app" && npm ci && npm run build)
  fi
done
cargo build --package presence --package settings --package app-store --package projects

# Only valid until the script ends; that signs nobody out, because the session
# holds nothing but messages.
fallback_key="base64:$(openssl rand -base64 32)"

run() {
  local app="$1" directory="$2" port="$3"
  set -a
  # shellcheck disable=SC1090
  . "./$directory.env.example"
  if [[ -f "$directory.env" ]]; then
    # shellcheck disable=SC1090
    . "./$directory.env"
  fi
  if [[ -n "$port" ]]; then
    APP_PORT="$port"
  fi
  if [[ "$app" != presence ]]; then
    APP_KEY="${APP_KEY:-$fallback_key}"
    if [[ -z "${CF_ACCESS_AUD:-}" ]]; then
      echo "CF_ACCESS_AUD is not set in $directory.env, so nobody can sign in through Cloudflare."
      CF_ACCESS_AUD=not-configured
    fi
  fi
  set +a
  exec "${CARGO_TARGET_DIR:-target}/debug/$app"
}

pids=()
# shellcheck disable=SC2329 # The trap calls it.
stop() {
  trap - EXIT INT TERM
  if ((${#pids[@]})); then
    kill "${pids[@]}" 2>/dev/null || true
    wait "${pids[@]}" 2>/dev/null || true
  fi
}
trap stop EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

start() {
  local app="$1"
  # The process substitution keeps $! the app itself, not the one that adds
  # its name to every line.
  (run "$@") > >(while IFS= read -r line; do printf '%-9s | %s\n' "$app" "$line"; done) 2>&1 &
  pids+=("$!")
}

start presence "" 3001
start settings "" ""
start app-store apps/app-store/ ""
start projects apps/projects/ ""

# One that stops takes the others with it, so that a mistake is noticed.
status=0
wait -n "${pids[@]}" || status=$?
echo "error: one of the apps stopped" >&2
exit "$((status == 0 ? 1 : status))"
