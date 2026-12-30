#!/bin/sh
# Records the demo with the model in Ollama on this computer. Usage: dev/demo/record.sh <output folder>
set -eu; cd "$(dirname "$0")/../.."; O=$1; mkdir -p "$O"; chmod 777 "$O"; rm -f "$O/marks.json"
docker build -q -t optimus-demo -f dev/demo/Dockerfile dev/demo > /dev/null
N=optimus-demo-run; docker rm -f $N > /dev/null 2>&1 || true
docker run -d --name $N --cap-add SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined --security-opt systempaths=unconfined --shm-size 512m -e TZ="${TZ:-Asia/Kolkata}" \
  --add-host host.docker.internal:host-gateway --add-host cafe-luz.test:127.0.0.1 --add-host shop.test:127.0.0.1 -v "$PWD":/src:ro -v "$O":/out --entrypoint sh optimus-demo -c '
  mkdir -p ~/.config/optimus ~/.local/share/optimus; printf "[browser]\nallow_private = [\"cafe-luz.test:8000\", \"shop.test:8000\"]\n" > ~/.config/optimus/config.toml; echo "{\"lock_start\": false}" > ~/.local/share/optimus/display.json
  python3 /src/dev/demo/songs.py; while [ ! -e /tmp/go ]; do sleep .1; done; exec /usr/local/libexec/optimus-try' > /dev/null
# A password for this throwaway account, so the desktop does not ask for one.
docker exec -u root $N sh -c 'echo "optimus:$(head -c 12 /dev/urandom | base64)" | chpasswd'; docker exec $N touch /tmp/go; sleep 5
docker exec -e ONLY="${ONLY:-}" -e MODEL="${MODEL:-muse-glimmer-1.5:latest}" $N python3 /src/dev/demo/play.py /out; docker rm -f $N > /dev/null
