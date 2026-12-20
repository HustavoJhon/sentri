#!/usr/bin/env bash
# Checks release archives before anything is published. Publishes nothing.
#
# Usage: scripts/verify-dist.sh [--version X.Y.Z] [--expect <target>]... <dir>
#
#   --version  Version every binary must report (default: Cargo.toml's).
#   --expect   A target that must have an archive (repeatable). Archives for
#              other targets are refused, so a release holds exactly these.
#
# For every archive in <dir>: its SHA256SUMS line matches, it unpacks into
# sentri-<target>/ holding exactly the binary, the READMEs, the changelog and
# the licenses, the binary is executable and, when it was built for this
# machine, `sentri --version` prints the expected version. Every line of
# SHA256SUMS must name an archive that exists. Exits non-zero on any problem.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)

version="" dir="" expected=()
while [ $# -gt 0 ]; do
    case "$1" in
        --version) version="$2"; shift ;;
        --expect) expected+=("$2"); shift ;;
        -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
        -*) echo "unknown option $1" >&2; exit 2 ;;
        *) dir="$1" ;;
    esac
    shift
done
[ -n "$dir" ] || { echo "usage: $0 [--version X.Y.Z] [--expect <target>]... <dir>" >&2; exit 2; }
dir=$(cd "$dir" && pwd)
[ -n "$version" ] || version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/Cargo.toml" | head -n1)
host=$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' || true)

problems=0
fail() { echo "  x $*" >&2; problems=$((problems + 1)); }
pass() { echo "  ok $*"; }

# A path for native Windows programs such as 7z (Git Bash), as is elsewhere.
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi; }

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

[ -f "$dir/SHA256SUMS" ] || { echo "no SHA256SUMS in $dir" >&2; exit 1; }
shopt -s nullglob
archives=("$dir"/sentri-*.tar.gz "$dir"/sentri-*.zip)
[ ${#archives[@]} -gt 0 ] || { echo "no archives in $dir" >&2; exit 1; }

# Every checksum line names a file that is here.
while read -r _ file; do
    file=${file#\*}
    [ -n "$file" ] || continue
    [ -f "$dir/$file" ] || fail "SHA256SUMS lists $file, which is missing"
done <"$dir/SHA256SUMS"

found_targets=()
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Linux builds must run on Ubuntu 22.04 / Debian 12 and anything newer.
max_glibc_minor=35

for archive in "${archives[@]}"; do
    file=$(basename "$archive")
    case "$file" in
        *.tar.gz) target=${file#sentri-}; target=${target%.tar.gz}; exe="" ;;
        *.zip) target=${file#sentri-}; target=${target%.zip}; exe=".exe" ;;
    esac
    found_targets+=("$target")
    echo "$file"
    want=$(awk -v f="$file" '{ g = $2; sub(/^\*/, "", g) } g == f { print $1; exit }' "$dir/SHA256SUMS")
    if [ -z "$want" ]; then
        fail "no SHA256SUMS entry"
        continue
    fi
    if [ "$want" = "$(sha256 "$archive")" ]; then pass "checksum"; else fail "checksum mismatch"; fi
    case "$target" in
        *windows*) [ -n "$exe" ] || fail "a Windows build must be a .zip" ;;
        *) [ -z "$exe" ] || fail "only Windows builds are .zip" ;;
    esac

    out="$work/$target"
    mkdir -p "$out"
    if [ -n "$exe" ]; then
        if command -v unzip >/dev/null; then
            unzip -q "$archive" -d "$out" || { fail "cannot unzip"; continue; }
        else
            7z x -bso0 -bsp0 "-o$(native "$out")" "$(native "$archive")" || { fail "cannot unzip"; continue; }
        fi
    else
        tar -xzf "$archive" -C "$out" || { fail "cannot untar"; continue; }
    fi
    listing=$(cd "$out" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | tr '\n' ' ')
    expected_listing=$(printf '%s\n' CHANGELOG.md LICENSE-APACHE LICENSE-MIT README.es.md README.md "sentri$exe" |
        sed "s|^|sentri-$target/|" | LC_ALL=C sort | tr '\n' ' ')
    if [ "$listing" = "$expected_listing" ]; then pass "contents"; else fail "contents: $listing"; fi

    bin="$out/sentri-$target/sentri$exe"
    [ -s "$bin" ] || { fail "empty or missing binary"; continue; }
    if [ -z "$exe" ] && [ ! -x "$bin" ]; then fail "binary is not executable"; fi
    case "$target" in
        *windows*)
            # A clean Windows has no Visual C++ runtime: it must be linked in.
            if LC_ALL=C grep -aqi 'vcruntime140' "$bin"; then
                fail "needs the Visual C++ runtime (vcruntime140.dll): build with +crt-static"
            else
                pass "self-contained (no Visual C++ runtime needed)"
            fi
            ;;
        *-linux-gnu)
            # Built on an old distribution so it runs on newer ones.
            glibc=$(LC_ALL=C grep -aoE 'GLIBC_2\.[0-9]+' "$bin" | sed 's/GLIBC_2\.//' | sort -n | tail -n1)
            if [ -n "$glibc" ] && [ "$glibc" -gt "$max_glibc_minor" ]; then
                fail "needs glibc 2.$glibc; the oldest supported is 2.$max_glibc_minor"
            else
                pass "needs glibc ≥ 2.${glibc:-?}"
            fi
            ;;
    esac
    if [ "$target" = "$host" ]; then
        got=$("$bin" --version 2>&1 | head -n1 | tr -d '\r')
        if [ "$got" = "sentri $version" ]; then pass "runs: $got"; else fail "--version printed '$got', expected 'sentri $version'"; fi
    else
        pass "built for $target (not run on $host)"
    fi
done

if [ ${#expected[@]} -gt 0 ]; then
    for t in "${expected[@]}"; do
        grep -qx -- "$t" < <(printf '%s\n' "${found_targets[@]}") || fail "missing archive for $t"
    done
    for t in "${found_targets[@]}"; do
        grep -qx -- "$t" < <(printf '%s\n' "${expected[@]}") || fail "unexpected archive for $t"
    done
fi

if [ $problems -gt 0 ]; then
    echo "$problems problem(s): do not publish these files" >&2
    exit 1
fi
echo "all ${#archives[@]} archive(s) verified for $version"
