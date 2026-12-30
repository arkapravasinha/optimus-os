#!/bin/sh
# Works out version numbers from the Git history. Nothing is kept in a file: the last tag is the last version.
#   dev/version.sh next [auto|patch|minor|major]   the next version, or nothing when no file people install has changed
#   dev/version.sh stamp <version>                 writes it into the source before a build
#   dev/version.sh notes <version>                 the text of a release
# Commit messages choose the step: "feat: ..." is a minor version, "feat!: ..." or "BREAKING CHANGE" a major one
# (a minor one while the version starts with 0), and anything else a patch.
set -eu; cd "${ROOT:-$(dirname "$0")/..}"
LAST=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2> /dev/null || true)
SHIPPED="core shell system try install compose.yaml Cargo.toml Cargo.lock .dockerignore"
case ${1:-} in
  next)
    [ -n "$LAST" ] || { echo 0.1.0; exit; }
    STEP=${2:-auto}
    if [ "$STEP" = auto ]; then
      # shellcheck disable=SC2086
      [ -n "$(git diff --name-only "$LAST" HEAD -- $SHIPPED)" ] || exit 0
      LOG=$(git log --format=%B "$LAST..HEAD"); STEP="patch"
      if echo "$LOG" | grep -qE '^[a-z]+(\([^)]*\))?!:|^BREAKING CHANGE'; then STEP=major
      elif echo "$LOG" | grep -qE '^feat(\([^)]*\))?:'; then STEP=minor; fi
      case "$LAST/$STEP" in v0.*/major) STEP=minor ;; esac
    fi
    echo "${LAST#v}" | awk -F. -v s="$STEP" '{ if (s == "major") print $1+1 ".0.0"; else if (s == "minor") print $1 "." $2+1 ".0"; else print $1 "." $2 "." $3+1 }' ;;
  stamp)
    echo "$2" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+$' || { echo "Not a version: $2" >&2; exit 1; }
    for f in core/Cargo.toml shell/Cargo.toml; do sed "s/^version = .*/version = \"$2\"/" "$f" > "$f.new"; mv "$f.new" "$f"; done
    awk -v v="$2" '/^version = / && ours { $0 = "version = \"" v "\"" } { ours = /^name = "optimus(-shell)?"$/; print }' Cargo.lock > Cargo.lock.new; mv Cargo.lock.new Cargo.lock ;;
  notes)
    printf '## What changed\n\n'
    if [ -n "$LAST" ]; then git log --reverse --no-merges --format='- %s' "$LAST..HEAD"; else echo "- The first version."; fi
    cat <<EOF

## Files

| File | What it is for |
|---|---|
| \`optimus-os.img.xz\` | Card image for the Raspberry Pi 4 |
| \`optimus-os.tgz\` | Installer for an existing Raspberry Pi OS Lite (64-bit, Debian 13) |
| \`install.ps1\`, \`install.sh\`, \`compose.yaml\` | What the one-line installers for Windows, Mac and Linux use |
| \`optimus-os-try.zip\` | Source to build the version for Windows, Mac and Linux yourself |
| \`optimus-demo.mp4\` | The introduction video |
| \`SHA256SUMS\` | Checksums, to see that a download is complete |

The container is \`ghcr.io/arkapravasinha/optimus-os:v$2\`, for Intel, AMD and ARM computers.

[How to install it](https://github.com/arkapravasinha/optimus-os#readme)
EOF
    ;;
  *) sed -n '2,8s/^# *//p' "$0"; exit 1 ;;
esac
