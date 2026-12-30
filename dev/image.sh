#!/bin/sh
# Builds dist/optimus-os.img, a complete system for the Raspberry Pi 4, from Debian and Raspberry Pi packages.
# Usage: [IMG=name in dist] dev/image.sh [public SSH key file]. Run dev/package.sh first.
set -eu; cd "$(dirname "$0")/.."
docker build -q -t optimus-image -f dev/image.Dockerfile dev >/dev/null
KEY=; [ -z "${1:-}" ] || KEY=$(cat "$1")
exec docker run --rm --cap-add SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined --security-opt systempaths=unconfined -e KEY="$KEY" -e IMG="${IMG:-optimus-os.img}" -v "$PWD":/src optimus-image sh /src/dev/image-build.sh
