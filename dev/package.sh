#!/bin/sh
# Builds everything and writes dist/optimus-os.tgz for the Pi.
set -eu; cd "$(dirname "$0")/.."; rm -rf dist/optimus-os; mkdir -p dist/optimus-os/bin
cp -R system/. dist/optimus-os/
dev/run.sh sh -c 'cargo build --release -q && cp /target/release/optimus /target/release/optimusd /target/release/optimus-shell /target/release/optimus-priv dist/optimus-os/bin/'
chmod +x dist/optimus-os/install.sh dist/optimus-os/optimus-desktop dist/optimus-os/optimus-vnc
rm -rf dist/optimus-os/image
if tar --version | grep -q GNU; then ROOT='--owner=root:0 --group=root:0'; else ROOT='--uid 0 --gid 0 --uname root --gname root'; fi
COPYFILE_DISABLE=1 tar --no-xattrs $ROOT -C dist -czf dist/optimus-os.tgz optimus-os; ls -lh dist/optimus-os.tgz
