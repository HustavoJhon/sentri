#!/usr/bin/env bash
# Prints the release notes of one version (its CHANGELOG.md section) and
# checks that a tag may be released.
#
# Usage: scripts/release-notes.sh [--source <dir>] <vX.Y.Z>
#
#   --source  The checkout of that tag whose Cargo.toml and CHANGELOG.md are
#             read (default: this script's repository).
#
# Fails when the tag is not vX.Y.Z, when it differs from the version in
# Cargo.toml, or when CHANGELOG.md has no non-empty "## [X.Y.Z]" section.
set -euo pipefail
source_dir="$(dirname "$0")/.."
if [ "${1:-}" = --source ]; then
    source_dir=${2:?--source needs a directory}
    shift 2
fi
cd "$source_dir"

tag=${1:-}
case "$tag" in
    v[0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "tag must look like vX.Y.Z, got '$tag'" >&2; exit 2 ;;
esac
version=${tag#v}
if ! [[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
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
repo=https://github.com/HustavoJhon/sentri
raw=https://raw.githubusercontent.com/HustavoJhon/sentri/main
dl="$repo/releases/download/$tag"
cat <<EOF

## Install

No Rust, Cargo or administrator rights needed. The installers download the
archive for your system from this release, check its SHA-256 against
\`SHA256SUMS\` and install one file, \`sentri\` (\`sentri.exe\` on Windows).

**Linux and macOS**

\`\`\`sh
curl -fsSL $raw/install.sh | sh
\`\`\`

Installs to \`~/.local/bin\`. If that is not on your PATH, the installer asks
before adding it to your bash, zsh or fish startup files.

**Windows 10/11** (PowerShell or Windows Terminal)

\`\`\`powershell
irm $raw/install.ps1 | iex
\`\`\`

Installs to \`%LOCALAPPDATA%\\Programs\\sentri\\bin\` and asks before adding it
to your user PATH. Then open a new terminal and run \`sentri\`.

**Android (Termux)**

\`\`\`sh
pkg upgrade && pkg install curl
curl -fsSL $raw/install.sh | bash
\`\`\`

Installs to \`\$PREFIX/bin\`, which is already on PATH. Termux has no
keyring: Google Calendar sync is not available there, and GitHub uses a
token from an environment variable (\`token_env\`).

**This exact version**: \`curl -fsSL $raw/install.sh | sh -s -- --tag $tag\`,
or on Windows \`& ([scriptblock]::Create((irm $raw/install.ps1))) -Tag $tag\`.

## Downloads

| System | Archive | Requirements |
|---|---|---|
| Linux x86_64 | [sentri-x86_64-unknown-linux-gnu.tar.gz]($dl/sentri-x86_64-unknown-linux-gnu.tar.gz) | glibc 2.35 or newer (Ubuntu 22.04+, Debian 12+, Fedora 36+, Arch) |
| Linux ARM64 | [sentri-aarch64-unknown-linux-gnu.tar.gz]($dl/sentri-aarch64-unknown-linux-gnu.tar.gz) | glibc 2.35 or newer |
| macOS Apple silicon | [sentri-aarch64-apple-darwin.tar.gz]($dl/sentri-aarch64-apple-darwin.tar.gz) | macOS 11 or newer (tested on 15) |
| macOS Intel | [sentri-x86_64-apple-darwin.tar.gz]($dl/sentri-x86_64-apple-darwin.tar.gz) | macOS 11 or newer (tested on 15) |
| Windows x86_64 (ARM64 runs it emulated) | [sentri-x86_64-pc-windows-msvc.zip]($dl/sentri-x86_64-pc-windows-msvc.zip) | Windows 10 or 11 |
| Android ARM64 (phones, tablets) | [sentri-aarch64-linux-android.tar.gz]($dl/sentri-aarch64-linux-android.tar.gz) | Termux on Android 7+ |
| Android x86_64 (emulators, Chromebooks) | [sentri-x86_64-linux-android.tar.gz]($dl/sentri-x86_64-linux-android.tar.gz) | Termux on Android 7+ |

Each archive holds one folder, \`sentri-<target>/\`, with the executable, the
READMEs, the changelog and the licenses. Nothing else is needed to run it,
and it starts without an internet connection.

**By hand**: download the archive and [SHA256SUMS]($dl/SHA256SUMS), then

\`\`\`sh
sha256sum --ignore-missing -c SHA256SUMS   # macOS: shasum -a 256 --ignore-missing -c SHA256SUMS
tar -xzf sentri-<target>.tar.gz
mkdir -p ~/.local/bin && cp sentri-<target>/sentri ~/.local/bin/
\`\`\`

\`\`\`powershell
Get-FileHash .\\sentri-x86_64-pc-windows-msvc.zip -Algorithm SHA256   # compare with SHA256SUMS
Expand-Archive .\\sentri-x86_64-pc-windows-msvc.zip
\`\`\`

## How each platform was tested

- Linux x86_64: used daily on a real machine, and in CI.
- Linux ARM64, macOS (Apple silicon and Intel), Windows x86_64: tests and
  smoke tests of the packaged binary in GitHub Actions, plus the installer on
  Linux (bash, zsh, fish), macOS Apple silicon (zsh) and Windows (PowerShell
  5.1 and 7). Not yet tried on a real Mac or Windows PC.
- Android (Termux) x86_64: tests, smoke tests and the installer inside a real
  Termux container. Android ARM64 (phones) is experimental: built, not yet
  run on a phone.

macOS builds are not signed or notarized. Installed with the installer they
run as they are; a copy downloaded with a browser is blocked by Gatekeeper
until you run \`xattr -d com.apple.quarantine sentri\`.

## Update, check, uninstall

| | Linux, macOS, Termux | Windows |
|---|---|---|
| Installed version | \`sentri --version\` | \`sentri --version\` |
| Check the installation | \`sentri doctor\` | \`sentri doctor\` |
| Update to the latest release | \`sentri update\` | \`sentri update\` |
| Uninstall, keeping your data | \`curl -fsSL $raw/install.sh \\| sh -s -- --uninstall\` | \`& ([scriptblock]::Create((irm $raw/install.ps1))) -Uninstall\` |

Updating and uninstalling never delete your configuration, database,
calendar, cache or logs. Deleting them takes \`--purge\` (\`-Purge\` on
Windows) and a confirmation.

Platform support, data locations and known limits:
[docs/platforms.md]($repo/blob/main/docs/platforms.md) ·
[installation guide]($repo/blob/main/docs/installation.md)
EOF
