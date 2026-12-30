#!/bin/sh
# Installs Optimus OS on a Mac or Linux computer, in a window of the web browser, or on a Raspberry Pi 4 as its system.
#   curl -fsSL https://raw.githubusercontent.com/arkapravasinha/optimus-os/main/install/install.sh | sh
# Commands, after "sh -s --": start (default), stop, update, uninstall, pi
set -eu
REPO=arkapravasinha/optimus-os
FILES=${OPTIMUS_FILES:-https://github.com/$REPO/releases/latest/download}
DIR=${OPTIMUS_DIR:-$HOME/.optimus-os}
export PORT="${PORT:-6080}"

say() { printf '%s\n' "$*"; }
fail() { printf 'Not installed: %s\n' "$*" >&2; exit 1; }
get() { curl -fsSL --retry 3 -o "$2" "$FILES/$1" || fail "could not download $1. Check the internet connection."; }

need_docker() {
  command -v docker > /dev/null || fail "Docker is missing. Install it from https://www.docker.com/products/docker-desktop/ (on Linux: https://docs.docker.com/engine/install/), start it, then run this again."
  docker info > /dev/null 2>&1 || fail "Docker is not running, or this account may not use it. Start Docker Desktop, then run this again."
  docker compose version > /dev/null 2>&1 || fail "this Docker has no 'docker compose'. Update Docker, then run this again."
}
compose() { docker compose -p optimus-os -f "$DIR/compose.yaml" "$@"; }

start() {
  need_docker
  mkdir -p "$DIR"; get compose.yaml "$DIR/compose.yaml.new"; mv "$DIR/compose.yaml.new" "$DIR/compose.yaml"
  if [ -z "${TZ:-}" ]; then TZ=$(readlink /etc/localtime 2> /dev/null | sed -n 's|.*/zoneinfo/||p'); fi
  export TZ="${TZ:-UTC}"
  say "Downloading Optimus OS (about 700 MB the first time)"
  compose pull || fail "could not download Optimus OS."
  compose up -d --no-build || fail "Optimus OS did not start. If port $PORT is in use, choose another one: PORT=6090"
  i=0; until curl -fs -o /dev/null "http://localhost:$PORT/"; do
    i=$((i + 1)); [ $i -lt 60 ] || fail "it did not answer within a minute. See: docker compose -p optimus-os logs"; sleep 1
  done
  say "Optimus OS is running: http://localhost:$PORT (only this computer can reach it)"
  [ -n "${OPTIMUS_NO_OPEN:-}" ] || { if command -v open > /dev/null; then open "http://localhost:$PORT"; elif command -v xdg-open > /dev/null; then xdg-open "http://localhost:$PORT" > /dev/null 2>&1; fi; } || true
}

pi() {
  [ "$(uname -s)" = Linux ] && [ "$(uname -m)" = aarch64 ] || fail "run this on the Raspberry Pi itself, with the 64-bit system."
  # shellcheck disable=SC1091
  [ "$(. /etc/os-release && echo "${VERSION_ID:-}")" = 13 ] || fail "this needs Raspberry Pi OS Lite (64-bit) based on Debian 13."
  T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
  say "Downloading Optimus OS"; get optimus-os.tgz "$T/optimus-os.tgz"; get SHA256SUMS "$T/SHA256SUMS"
  (cd "$T" && grep ' optimus-os.tgz$' SHA256SUMS | sha256sum -c --status) || fail "the download is damaged. Run this again."
  tar -xzf "$T/optimus-os.tgz" -C "$T"
  say "This turns the Pi into Optimus OS. Your files stay. It asks for your password."
  (cd "$T/optimus-os" && sudo ./install.sh)
  say "Restart the Pi to begin: sudo reboot"
}

case "${1:-start}" in
  start | update) start ;;
  stop) need_docker; [ -f "$DIR/compose.yaml" ] || fail "nothing is installed in $DIR."; compose down; say "Stopped. Your settings and files are kept." ;;
  uninstall)
    need_docker; [ -f "$DIR/compose.yaml" ] || fail "nothing is installed in $DIR."
    # What the owner made is erased only when asked for by name.
    if [ "${2:-}" = --erase ]; then compose down -v --rmi all; say "Removed, together with everything kept inside."
    else compose down --rmi all; say "Removed. Your settings and files are kept in a Docker volume. To erase them too: uninstall --erase"; fi
    [ "${2:-}" != --erase ] || { rm -f "$DIR/compose.yaml"; rmdir "$DIR" 2> /dev/null || true; } ;;
  pi) pi ;;
  *) fail "unknown command '$1'. Use start, stop, update, uninstall or pi." ;;
esac
