#!/bin/sh
# Builds once, then runs the test groups at the same time, each in its own container as an ordinary user. Usage: dev/e2e.sh [log folder]
cd "$(dirname "$0")/.." && OUT=${1:-$(mktemp -d)} && mkdir -p "$OUT/say" && rm -f "$OUT"/e2e-*.log && { [ -n "$PREBUILT" ] || dev/run.sh sh -c "cargo build --profile ${PROFILE:=release} -q -p optimus -p optimus-shell && chmod -R a+rX /target/$PROFILE"; } || exit 1
# Recordings for the on-device speech tests, made with the voices of the Mac this runs on.
if command -v say > /dev/null; then
  say -v Samantha -o "$OUT/say/time.wav" --data-format=LEI16@16000 "what time is it"; say -v Samantha -o "$OUT/say/weather.wav" --data-format=LEI16@16000 "the weather is nice in the garden today"
  say -v Samantha -o "$OUT/say/wake.wav" --data-format=LEI16@16000 "hey optimus"; chmod -R a+rX "$OUT/say"
fi
ALL=${GROUPS_TO_RUN:-pages files agents models memory voice apps music system secure cli control calendar}
for g in $ALL; do
  DOCKER_ARGS="$DOCKER_ARGS -v $OUT/say:/say:ro -e BIN=/target/$PROFILE" dev/run.sh sh -c "mkdir -p /etc/chromium/policies/managed && cp system/chromium-policy.json /etc/chromium/policies/managed/optimus.json && exec su optimus -c 'cd /tmp && python3 /src/dev/e2e.py $g'" > "$OUT/e2e-$g.log" 2>&1 &
done; wait
[ -n "$GROUPS_TO_RUN" ] || python3 dev/uses.py "$OUT" || UNUSED=1
grep -hE "^FAIL|passed|Error" "$OUT"/e2e-*.log
# A group that left no result has failed.
for g in $ALL; do grep -qE "[1-9][0-9]* passed, 0 failed" "$OUT/e2e-$g.log" || { echo "FAILED GROUP $g"; UNUSED=1; }; done
[ -z "$UNUSED" ]
