#!/bin/sh
# Measures which lines the unit tests and the whole-system tests run. Usage: dev/coverage.sh [log folder]
cd "$(dirname "$0")/.." && export OUT="${1:-$(mktemp -d)}" && rm -rf "$OUT/prof" && mkdir -p "$OUT/prof" && chmod 777 "$OUT/prof"
# Counting continues into the file while the program runs, so programs that are stopped by force count too.
export DOCKER_ARGS="-v $OUT/prof:/prof -e LLVM_PROFILE_FILE=/prof/%p-%m%c.profraw"
FLAGS='RUSTFLAGS="-Cinstrument-coverage -Cllvm-args=-runtime-counter-relocation" CARGO_TARGET_DIR=/target/cov CARGO_INCREMENTAL=0'
dev/run.sh sh -c "export $FLAGS; cargo test -q -p optimus --profile quick 2>&1 | grep 'test result: [oF].* [1-9][0-9]* passed'; cargo build -q --profile quick; chmod -R a+rX /target/cov" || exit 1
PROFILE=cov/quick PREBUILT=1 dev/e2e.sh "$OUT"
dev/run.sh sh -c 'T=$(dirname $(find /usr/local/rustup -name llvm-cov | head -1)); $T/llvm-profdata merge -sparse --failure-mode=warn /prof/*.profraw -o /prof/all.profdata 2>&1 | tail -3
  O=$(find /target/cov/quick -type f -perm -u+x \( -name "optimus*" -o -name "optimusd*" \) ! -name "*.*" ! -path "*build-script*" | sort -u | sed "s/^/-object /")
  i=0; for o in $(echo $O | sed "s/-object//g"); do i=$((i+1)); $T/llvm-cov export -format=lcov -instr-profile /prof/all.profdata $o -ignore-filename-regex="registry|rustc|rustlib|/target/" > /prof/$i.lcov 2>/dev/null; done; chmod a+r /prof/*'
python3 dev/coverage.py "$OUT/prof"
