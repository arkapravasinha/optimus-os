#!/bin/sh
# Opens the Pi's screen on this Mac through an encrypted SSH connection. Press Ctrl+C here to disconnect.
HOST=${1:-optimus}
SOCK=$(ssh "$HOST" 'echo /run/user/$(id -u)/optimus-vnc.sock') || exit 1
ssh "$HOST" 'sed -n s/^password=//p ~/.config/optimus/vnc' | tr -d '\n' | pbcopy
ssh -N -o ExitOnForwardFailure=yes -L "127.0.0.1:5901:$SOCK" "$HOST" & T=$!
trap 'kill $T' EXIT INT TERM
echo "The screen password is on your clipboard. When Screen Sharing asks for a password, press Cmd+V and let it remember it."
sleep 1; open vnc://optimus@127.0.0.1:5901; wait $T
