#!/bin/sh
# Starts the desktop on a screen that only exists in memory and shows it in the web browser of this computer.
export XDG_RUNTIME_DIR=/tmp/run XDG_CURRENT_DESKTOP=labwc:wlroots WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
mkdir -p -m 700 "$XDG_RUNTIME_DIR"; rm -rf "$XDG_RUNTIME_DIR"/*
# A model that runs on this computer is found at the same address as on the Pi.
socat TCP-LISTEN:11434,bind=127.0.0.1,fork,reuseaddr TCP:host.docker.internal:11434 2>/dev/null &
# Only the page served here may connect, not any other page that is open in the same browser.
P=${PORT:-6080}
websockify --web /usr/local/share/optimus/web --auth-plugin ExpectOrigin --auth-source "http://localhost:$P http://127.0.0.1:$P" 6080 --unix-target="$XDG_RUNTIME_DIR/screen.sock" >/dev/null 2>&1 &
echo "Open http://localhost:$P"
exec dbus-run-session -- labwc -C /usr/local/share/optimus/labwc
