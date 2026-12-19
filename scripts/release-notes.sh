#!/usr/bin/env bash
# Prints the release notes of one version (its CHANGELOG.md section) and
# checks that a tag may be released.
#
# Usage: scripts/release-notes.sh <vX.Y.Z>
#
# Fails when the tag is not vX.Y.Z, when it differs from the version in
# Cargo.toml, or when CHANGELOG.md has no non-empty "## [X.Y.Z]" section.
set -euo pipefail
cd "$(dirname "$0")/.."

tag=${1:-}
case "$tag" in
    v[0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "tag must look like vX.Y.Z, got '$tag'" >&2; exit 2 ;;
esac
version=${tag#v}
if ! printf '%s' "$version" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'; then
    echo "$tag is not a semantic version (vMAJOR.MINOR.PATCH)" >&2
    exit 2
fi
cargo_version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
if [ "$cargo_version" != "$version" ]; then
    echo "Cargo.toml says $cargo_version, the tag is $tag" >&2
    exit 1
fi
notes=$(awk -v v="$version" '
    index($0, "## [" v "]") == 1 { on = 1; next }
    on && /^## \[/ { exit }
    on { print }
' CHANGELOG.md | sed -e '/./,$!d')
if [ -z "$(printf '%s' "$notes" | tr -d '[:space:]')" ]; then
    echo "CHANGELOG.md has no notes under '## [$version]'" >&2
    exit 1
fi
printf '%s\n' "$notes"
cat <<EOF

### Install

- Linux, macOS, Termux: \`curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh\`
- Windows (PowerShell): \`irm https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.ps1 | iex\`

Every archive is listed with its SHA-256 in \`SHA256SUMS\`; both installers
verify it before installing. See docs/installation.md and docs/platforms.md.
EOF
