#!/bin/sh
# Works OpenSCAD, VLC and Arduino by name through to the result, without a picture. Builds an image that has them. Usage: dev/by-name.sh
set -e; cd "$(dirname "$0")/.."; docker image inspect optimus-dev > /dev/null 2>&1 || dev/run.sh true
docker build -q -t optimus-apps -f dev/apps.Dockerfile dev > /dev/null; dev/run.sh sh -c 'cargo build --release -q -p optimus && chmod -R a+rX /target/release'
exec docker run --rm -e BIN=/target/release -v "$PWD":/src -v optimus-target:/target --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  --cap-add SYS_ADMIN --security-opt systempaths=unconfined optimus-apps su optimus -c 'cd /tmp && python3 /src/dev/e2e.py by-name'
