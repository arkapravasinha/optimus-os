#!/bin/sh
# Checks dev/version.sh in a repository of its own.
set -eu; V=$(cd "$(dirname "$0")" && pwd)/version.sh; ROOT=$(mktemp -d); export ROOT; cd "$ROOT"; BAD=0
git init -q .; git config user.name test; git config user.email test@example.com; mkdir core shell docs
for p in core shell; do printf '[package]\nname = "x"\nversion = "0.1.0"\n\n[dependencies]\nserde = { version = "1" }\n' > $p/Cargo.toml; done
printf '[[package]]\nname = "optimus"\nversion = "0.1.0"\n\n[[package]]\nname = "optimus-shell"\nversion = "0.1.0"\n\n[[package]]\nname = "other"\nversion = "0.1.0"\n' > Cargo.lock
c() { echo "$1" >> "$2"; git add -A; git commit -qm "$1"; }
is() { if [ "$2" = "$3" ]; then echo "PASS $1"; else echo "FAIL $1: got '$2', expected '$3'"; BAD=1; fi; }
c first core/a; is "the first version" "$("$V" next)" 0.1.0
git tag v0.1.0; is "nothing new, no version" "$("$V" next)" ""
c "feat: words" docs/a; is "only documents, no version" "$("$V" next)" ""
c "Fix the clock" core/a; git tag v0.1.1; c "Fix a thing" core/a; is "a fix" "$("$V" next)" 0.1.2
c "feat(chat): more" core/a; is "a feature" "$("$V" next)" 0.2.0
c "feat!: other" core/a; is "a break before 1.0" "$("$V" next)" 0.2.0
is "chosen by hand" "$("$V" next major)" 1.0.0
git tag v1.9.9; c "Fix" core/a; is "a fix after 1.9.9" "$("$V" next)" 1.9.10
c "fix!: gone" core/a; is "a break after 1.0" "$("$V" next)" 2.0.0
is "notes list the changes" "$("$V" notes 2.0.0 | grep -c '^- ')" 2
"$V" stamp 2.0.0; is "written into the source" "$(grep -h '^version' core/Cargo.toml shell/Cargo.toml Cargo.lock | tr '\n' ' ')" 'version = "2.0.0" version = "2.0.0" version = "2.0.0" version = "2.0.0" version = "0.1.0" '
if "$V" stamp '1.0;x' 2> /dev/null; then is "odd versions are refused" yes no; else echo "PASS odd versions are refused"; fi
rm -rf "$ROOT"; exit $BAD
