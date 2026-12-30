#!/bin/sh
# Lets the Pi use the models in Ollama on this Mac, through an encrypted SSH connection. Keep it open; press Ctrl+C to stop.
HOST=${1:-optimus}
curl -sf -m 5 http://127.0.0.1:11434/api/version > /dev/null || { echo "Ollama is not running on this Mac. Open Ollama, then start this again."; exit 1; }
echo "The Pi can use this Mac's models while this window stays open. Press Ctrl+C to stop."
# The Mac stays awake meanwhile, and a lost connection is made again.
while :; do
  caffeinate -i ssh -N -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o ConnectTimeout=10 -R 127.0.0.1:11434:127.0.0.1:11434 "$HOST"
  echo "Not connected. Trying again in 5 seconds."; sleep 5
done
