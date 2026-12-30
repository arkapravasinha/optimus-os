#!/bin/sh
# Starts dist/optimus-os.img, or IMG in dist, in an emulated Raspberry Pi 4 and checks that Optimus comes up by itself. Works on a copy. Usage: dev/boot-test.sh [folder for a picture]
cd "$(dirname "$0")/.." && exec docker run --rm -e IMG="${IMG:-optimus-os.img}" ${1:+-v "$1":/shots} -v "$PWD":/src:ro optimus-image sh /src/dev/boot-test-inner.sh
