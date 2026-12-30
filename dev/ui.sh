#!/bin/sh
# Walks through the real desktop and saves pictures. Usage: dev/ui.sh <existing output folder>
cd "$(dirname "$0")/.." && exec docker run --rm $DOCKER_ARGS -e NAVX -e QUICK -e NOKEY -e EXTRA -e BIN -v "$PWD":/src -v optimus-target:/target -v "$1":/shots --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  --cap-add SYS_ADMIN --security-opt systempaths=unconfined optimus-dev sh -c '
  install -D -m 755 ${BIN:-/target/release}/optimus-priv /usr/local/libexec/optimus-priv; install -D -m 644 /src/system/lock.jpg /usr/local/share/optimus/lock.jpg
  echo "optimus ALL=(root) NOPASSWD: /usr/local/libexec/optimus-priv" > /etc/sudoers.d/optimus; chmod 440 /etc/sudoers.d/optimus
  # The first start and the tour of the lock begin without a password.
  [ -n "$NOKEY" ] || [ "$EXTRA" = lock ] || echo "optimus:a throwaway one" | chpasswd
  exec su optimus -c "cd /tmp && python3 /src/dev/ui.py /shots"'
