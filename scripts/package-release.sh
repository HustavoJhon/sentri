#!/usr/bin/env bash
# Packs a release archive the way install.sh expects it. Publishes nothing.
#
# Usage: scripts/package-release.sh [--target <triple>] [--bin <path>] [--out <dir>]
#
#   --target  Rust target triple (default: this machine's).
#   --bin     An already built binary (default: cargo build --release --locked).
#   --out     Output directory (default: dist/).
#
# Writes <out>/sentri-<target>.tar.gz (holding sentri-<target>/sentri and the
# READMEs) and rewrites <out>/SHA256SUMS for every archive in <out>.
set -euo pipefail
cd "$(dirname "$0")/.."

target="" bin="" out="dist"
while [ $# -gt 0 ]; do
    case "$1" in
        --target) target="$2"; shift ;;
        --bin) bin="$2"; shift ;;
        --out) out="$2"; shift ;;
        -h | --help) sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

[ -n "$target" ] || target=$(rustc -vV | sed -n 's/^host: //p')
if [ -z "$bin" ]; then
    cargo build --release --locked -p sentri-cli --target "$target"
    bin="${CARGO_TARGET_DIR:-target}/$target/release/sentri"
fi
[ -x "$bin" ] || { echo "no executable at $bin" >&2; exit 1; }
"$bin" --version >/dev/null

mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
name="sentri-$target"
mkdir "$stage/$name"
cp "$bin" "$stage/$name/sentri"
cp README.md README.es.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE "$stage/$name/"
# Reproducible ordering, owner and timestamps where GNU tar allows it.
if tar --version 2>/dev/null | grep -q GNU; then
    tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='@0' \
        -C "$stage" -czf "$out/$name.tar.gz" "$name"
else
    tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
fi

(
    cd "$out"
    if command -v sha256sum >/dev/null; then
        sha256sum -- *.tar.gz >SHA256SUMS
    else
        shasum -a 256 -- *.tar.gz >SHA256SUMS
    fi
)
echo "$out/$name.tar.gz"
cat "$out/SHA256SUMS"
