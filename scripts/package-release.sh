#!/usr/bin/env bash
# Packs a release archive the way the installers expect it. Publishes nothing.
#
# Usage: scripts/package-release.sh [--target <triple>] [--bin <path>] [--out <dir>]
#
#   --target  Rust target triple (default: this machine's).
#   --bin     An already built binary (default: cargo build --release --locked).
#   --out     Output directory (default: dist/).
#
# Writes <out>/sentri-<target>.tar.gz (.zip for Windows), holding
# sentri-<target>/sentri[.exe], the READMEs, the changelog and the licenses,
# and rewrites <out>/SHA256SUMS for every archive in <out>.
set -euo pipefail
cd "$(dirname "$0")/.."

target="" bin="" out="dist"
while [ $# -gt 0 ]; do
    case "$1" in
        --target) target="$2"; shift ;;
        --bin) bin="$2"; shift ;;
        --out) out="$2"; shift ;;
        -h | --help) sed -n '2,13p' "$0"; exit 0 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
    shift
done

host=$(rustc -vV | sed -n 's/^host: //p')
[ -n "$target" ] || target=$host
exe=""
case "$target" in *windows*) exe=".exe" ;; esac
if [ -z "$bin" ]; then
    cargo build --release --locked -p sentri-cli --target "$target"
    bin="${CARGO_TARGET_DIR:-target}/$target/release/sentri$exe"
fi
[ -f "$bin" ] || { echo "no binary at $bin" >&2; exit 1; }
# A cross-compiled binary cannot run here; verify-dist.sh checks it on its
# own system.
if [ "$target" = "$host" ]; then
    "$bin" --version >/dev/null
fi

mkdir -p "$out"
out=$(cd "$out" && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
name="sentri-$target"
mkdir "$stage/$name"
cp "$bin" "$stage/$name/sentri$exe"
chmod 755 "$stage/$name/sentri$exe"
cp README.md README.es.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE "$stage/$name/"

if [ -n "$exe" ]; then
    archive="$out/$name.zip"
    rm -f "$archive"
    if command -v zip >/dev/null; then
        (cd "$stage" && zip -qrX "$archive" "$name")
    elif command -v 7z >/dev/null; then
        (cd "$stage" && 7z a -tzip -bso0 -bsp0 "$archive" "$name")
    else
        # Git Bash on Windows: let PowerShell write the zip.
        (cd "$stage" && powershell -NoProfile -Command \
            "Compress-Archive -Path '$name' -DestinationPath '$(cygpath -w "$archive" 2>/dev/null || echo "$archive")'")
    fi
elif grep -q GNU < <(tar --version 2>/dev/null); then
    # Reproducible ordering, owner and timestamps where GNU tar allows it.
    archive="$out/$name.tar.gz"
    tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='@0' \
        -C "$stage" -cf - "$name" | gzip -n >"$archive"
else
    archive="$out/$name.tar.gz"
    tar -C "$stage" -cf - "$name" | gzip -n >"$archive"
fi

(
    cd "$out"
    shopt -s nullglob
    archives=(sentri-*.tar.gz sentri-*.zip)
    if command -v sha256sum >/dev/null; then
        sha256sum -- "${archives[@]}" >SHA256SUMS
    else
        shasum -a 256 -- "${archives[@]}" >SHA256SUMS
    fi
)
echo "$archive"
cat "$out/SHA256SUMS"
