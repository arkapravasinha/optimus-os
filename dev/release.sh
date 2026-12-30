#!/bin/sh
# Writes everything to give to others into dist/release: the card image, the installer and the version to try without a Pi.
set -eu; cd "$(dirname "$0")/.."; R=dist/release; rm -rf $R; mkdir -p $R
dev/package.sh; cp dist/optimus-os.tgz $R/
# Without an SSH key, or the maker of the image could get into everyone's Pi.
IMG=release/optimus-os.img dev/image.sh > /dev/null
xz -T0 -3 -c $R/optimus-os.img > $R/optimus-os.img.xz; rm -f $R/optimus-os.img
T=$(mktemp -d); mkdir "$T/optimus-os"; cp -R Cargo.toml Cargo.lock compose.yaml .dockerignore README.md LICENSE core shell system try "$T/optimus-os/"
find "$T" \( -name .DS_Store -o -name target \) -prune -exec rm -rf {} +; (cd "$T" && zip -qr try.zip optimus-os); mv "$T/try.zip" $R/optimus-os-try.zip; rm -rf "$T"
# What the installers for Windows, Mac and Linux fetch.
cp compose.yaml install/install.sh install/install.ps1 $R/
(cd $R && shasum -a 256 * > SHA256SUMS); ls -lh $R
