#!/bin/sh
# Turns Raspberry Pi OS Lite (64-bit, Debian 13) into Optimus OS. Undo with: sudo ./install.sh --remove
set -eu
cd "$(dirname "$0")"
[ "$(id -u)" = 0 ] || { echo "Run with: sudo ./install.sh"; exit 1; }
USER_NAME=${SUDO_USER:-}
[ -n "$USER_NAME" ] && [ "$USER_NAME" != root ] || { echo "Log in as the owner's account and use sudo."; exit 1; }
case $USER_NAME in *[!a-z0-9_-]*) echo "Unsupported account name."; exit 1;; esac
[ "$(dpkg --print-architecture)" = arm64 ] || { echo "This needs a 64-bit Raspberry Pi OS."; exit 1; }
. /etc/os-release; [ "${VERSION_ID:-}" = 13 ] || { echo "This needs Debian 13 (trixie)."; exit 1; }

if [ "${1:-}" = --remove ]; then
  systemctl disable --now optimus-desktop.service || true; systemctl unmask wayvnc.service 2>/dev/null || true
  rm -f /usr/local/bin/optimus /usr/local/bin/optimusd /usr/local/bin/optimus-shell /usr/local/libexec/optimus-priv /usr/local/libexec/optimus-desktop /usr/local/libexec/optimus-vnc \
    /etc/systemd/system/optimus-desktop.service /etc/systemd/user/optimusd.service /etc/systemd/user/optimus-shell.service /etc/systemd/user/optimus-vnc.service \
    /etc/sudoers.d/optimus /etc/polkit-1/rules.d/49-optimus.rules /etc/chromium/policies/managed/optimus.json
  rm -rf /usr/local/share/optimus
  systemctl daemon-reload; systemctl start getty@tty1.service || true
  echo "Optimus was removed. Your settings and action log are still in your home folder."
  exit 0
fi

echo "1/3 Installing software"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends labwc wayvnc wlrctl wtype grim wlr-randr chromium chromium-sandbox bubblewrap pipewire pipewire-alsa pipewire-pulse wireplumber \
  xwayland foot mousepad pcmanfm galculator gpicview atril mpv mpv-mpris xarchiver playerctl wl-clipboard mako-notifier swayidle swaylock wlopm \
  espeak-ng pocketsphinx pocketsphinx-en-us at-spi2-core libatk-adaptor libgail-common pipewire-bin adwaita-icon-theme fonts-manrope fonts-dejavu-core fonts-noto-color-emoji dbus-user-session polkitd ca-certificates xkb-data desktop-file-utils libspa-0.2-bluetooth
# The Pi's Bluetooth chip needs its firmware, or it keeps a placeholder address that every such Pi shares.
if apt-cache show bluez-firmware > /dev/null 2>&1; then apt-get install -y -q --no-install-recommends bluez-firmware; fi

echo "2/3 Installing Optimus"
sub() { sed "s/@USER@/$USER_NAME/g" "$1" > "$2"; chmod "$3" "$2"; }
install -d /usr/local/libexec /usr/local/share/optimus/labwc /etc/chromium/policies/managed /etc/polkit-1/rules.d /etc/systemd/user
install -m 755 bin/optimus bin/optimusd bin/optimus-shell /usr/local/bin/
install -m 755 bin/optimus-priv optimus-desktop optimus-vnc /usr/local/libexec/
install -m 644 labwc/rc.xml labwc/autostart labwc/themerc-override /usr/local/share/optimus/labwc/
install -m 644 lock.jpg /usr/local/share/optimus/lock.jpg
install -m 644 mako /usr/local/share/optimus/mako
install -m 644 chromium-policy.json /etc/chromium/policies/managed/optimus.json
install -m 644 units/optimusd.service units/optimus-shell.service units/optimus-vnc.service /etc/systemd/user/
sub units/optimus-desktop.service /etc/systemd/system/optimus-desktop.service 644
sub polkit.rules /etc/polkit-1/rules.d/49-optimus.rules 644
T=$(mktemp); echo "$USER_NAME ALL=(root) NOPASSWD: /usr/local/libexec/optimus-priv" > "$T"
visudo -cqf "$T"; install -m 440 "$T" /etc/sudoers.d/optimus; rm -f "$T"
for g in audio video render input netdev bluetooth; do getent group $g >/dev/null && usermod -aG $g "$USER_NAME"; done

echo "3/3 Starting"
systemctl enable optimus-desktop.service
# Debian's own remote screen service would start a second, unprotected one.
systemctl disable --now wayvnc.service wayvnc-control.service 2>/dev/null || true; systemctl mask wayvnc.service 2>/dev/null || true
[ -z "${OPTIMUS_IMAGE:-}" ] || exit 0 # Nothing runs yet while a card image is being built.
systemctl daemon-reload
systemctl restart optimus-desktop.service
echo "Optimus is installed and starts by itself from now on."
echo "Next, as $USER_NAME: optimus key anthropic"
