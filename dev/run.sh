#!/bin/sh
# Runs a command in the build container with cached downloads and build output.
cd "$(dirname "$0")/.." && exec docker run --rm $DOCKER_ARGS -v "$PWD":/src -w /src -v optimus-cargo:/usr/local/cargo/registry -v optimus-target:/target \
  -e CARGO_TARGET_DIR=/target --security-opt seccomp=unconfined --security-opt apparmor=unconfined --cap-add SYS_ADMIN --add-host rebind.test:127.0.0.1 --security-opt systempaths=unconfined optimus-dev "$@"
