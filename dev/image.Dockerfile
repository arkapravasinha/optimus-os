# Tools that write and test the card image.
FROM --platform=linux/arm64 debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends mmdebstrap dosfstools mtools e2fsprogs fdisk xz-utils qemu-system-arm ca-certificates arch-test python3
