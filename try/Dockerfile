# Optimus OS in a window, for looking at it without a Raspberry Pi. Works on Intel, AMD and Apple computers.
FROM rust:slim-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libxkbcommon-dev libfontconfig-dev libwayland-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY core core
COPY shell shell
RUN cargo build --release -q && mkdir /out && cp target/release/optimus target/release/optimusd target/release/optimus-shell target/release/optimus-priv /out/

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    labwc wayvnc wlrctl wtype grim wlr-randr chromium chromium-sandbox bubblewrap pipewire pipewire-bin wireplumber xwayland foot mousepad pcmanfm galculator \
    gpicview atril mpv mpv-mpris playerctl wl-clipboard mako-notifier swayidle swaylock wlopm espeak-ng pocketsphinx pocketsphinx-en-us at-spi2-core \
    adwaita-icon-theme papirus-icon-theme fonts-manrope fonts-dejavu-core fonts-noto-color-emoji xkb-data dbus dbus-daemon sudo ca-certificates procps \
    novnc websockify socat tini tzdata \
 && useradd -m -u 1000 -s /bin/bash optimus
COPY --from=build /out/optimus /out/optimusd /out/optimus-shell /usr/local/bin/
COPY --from=build /out/optimus-priv /usr/local/libexec/
COPY system/labwc/rc.xml system/labwc/themerc-override try/autostart /usr/local/share/optimus/labwc/
COPY system/lock.jpg system/mako /usr/local/share/optimus/
COPY system/chromium-policy.json /etc/chromium/policies/managed/optimus.json
COPY try/index.html /usr/local/share/optimus/web/
COPY try/start.sh /usr/local/libexec/optimus-try
RUN ln -s /usr/share/novnc/* /usr/local/share/optimus/web/ 2>/dev/null; chmod 755 /usr/local/libexec/optimus-try /usr/local/share/optimus/labwc/autostart; chmod 644 /etc/chromium/policies/managed/optimus.json \
 && echo 'optimus ALL=(root) NOPASSWD: /usr/local/libexec/optimus-priv' > /etc/sudoers.d/optimus && chmod 440 /etc/sudoers.d/optimus && visudo -cq
USER optimus
WORKDIR /home/optimus
EXPOSE 6080
ENTRYPOINT ["tini", "-g", "--", "/usr/local/libexec/optimus-try"]
