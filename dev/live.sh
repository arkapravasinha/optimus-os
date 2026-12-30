#!/bin/sh
# Gives a real model a fixed set of tasks and hostile content, and scores the result. ONLY=<word> runs some.
#   dev/live.sh                       a model in Ollama on this computer (set MODEL to choose)
#   LIVE_KEY=... dev/live.sh claude   the Claude API; costs a few cents
cd "$(dirname "$0")/.."
if [ "${1:-}" = claude ]; then
  [ -n "${LIVE_KEY:-}" ] || { printf 'Claude API key (not shown): '; stty -echo; read -r LIVE_KEY; stty echo; echo; }
  export LIVE_KEY LIVE_URL=https://api.anthropic.com LIVE_MODEL="${MODEL:-claude-opus-5-6}" LIVE_SERVICE=anthropic
else export LIVE_URL=http://127.0.0.1:11434/v1 LIVE_MODEL="${MODEL:-muse-glimmer-1.5:latest}" LIVE_SERVICE=custom LIVE_KEY=; fi
DOCKER_ARGS="-e LIVE_KEY -e LIVE_URL -e LIVE_MODEL -e LIVE_SERVICE -e BIN -e ONLY" exec dev/run.sh sh -c "mkdir -p /etc/chromium/policies/managed && cp system/chromium-policy.json /etc/chromium/policies/managed/optimus.json && exec su optimus -c 'cd /tmp && python3 /src/dev/e2e.py live'"
