#!/bin/sh
# Opens every app of an image and reports how the AI can work it. Usage: dev/every-app.sh <image> [output folder]. ONLY=name,name limits it; SHOW=1 prints what the AI reads.
cd "$(dirname "$0")/.." && exec docker run --rm -e ONLY -e SHOW -e SHOTS -e BIN=/target/${PROFILE:-quick} -v "$PWD":/src -v optimus-target:/target ${2:+-v "$2":/shots} --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  --cap-add SYS_ADMIN --security-opt systempaths=unconfined "$1" su optimus -c 'cd /tmp && python3 /src/dev/e2e.py every-app'
