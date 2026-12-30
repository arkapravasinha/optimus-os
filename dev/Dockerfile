# Build and test image. Same Debian release and CPU architecture as the Raspberry Pi.
FROM --platform=linux/arm64 rust:slim-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    chromium bubblewrap labwc wayvnc wlrctl wtype grim foot wireplumber pipewire \
    playerctl python3 procps ca-certificates libnss3-tools pkg-config \
    libxkbcommon-dev libfontconfig-dev libwayland-dev fonts-dejavu-core fonts-manrope wlr-randr dbus openssl \
    pipewire-bin espeak-ng pocketsphinx pocketsphinx-en-us at-spi2-core libglib2.0-bin wl-clipboard mako-notifier swayidle swaylock sudo wlopm \
    xwayland mpv-mpris mpv mousepad pcmanfm galculator gnome-text-editor adwaita-icon-theme papirus-icon-theme \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -m -u 1000 optimus
RUN rustup component add llvm-tools
