#!/usr/bin/env bash
# Runs a built `sentri` through everyday commands in a throwaway
# configuration: SQLite persistence, backups, doctor and, with --network,
# one HTTPS download (the platform's TLS roots). Never touches the real
# configuration or data.
#
# Usage: scripts/smoke-cli.sh [--network] <path to sentri> [work dir]
#
# Works in bash on Linux, macOS, Termux and Git Bash on Windows.
set -euo pipefail

network=0
if [ "${1:-}" = --network ]; then network=1; shift; fi
bin=${1:?usage: smoke-cli.sh [--network] <sentri> [work dir]}
work=${2:-$(mktemp -d)}
mkdir -p "$work"

# Paths as the binary sees them (C:/... on Windows, for TOML too).
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi; }
cfg="$work/config.toml"
cat >"$cfg" <<EOF
[storage]
database = "$(native "$work")/sentri.db"

[ui]
images = "halfblock"
EOF

problems=0
step() { printf '\n> %s\n' "$*"; }
expect() {
    # expect <what> <needle> <text>
    if printf '%s' "$3" | grep -qF -- "$2"; then echo "  ok $1"; else echo "  x $1: no '$2' in:"; printf '%s\n' "$3" | sed 's/^/    /'; problems=$((problems + 1)); fi
}
s() { "$bin" --config "$(native "$cfg")" "$@" 2>&1 | tr -d '\r'; }

step version
expect "version" "sentri " "$("$bin" --version 2>&1)"

step "add (offline: the page cannot be fetched, the entry is kept)"
out=$(s add "https://sentri-smoke.invalid/event" --title "Smoke test event" --category event --starts 2030-01-15)
expect "added" "Added #1: Smoke test event" "$out"

step "save, then read it back from SQLite in a new process"
expect "saved flag" "saved set" "$(s save 1)"
expect "saved list" "Smoke test event" "$(s saved)"
expect "status" "Total 1" "$(s status)"
expect "show" "Smoke test event" "$(s show 1)"

step "backup"
expect "backup" "Backup written" "$(s backup "$(native "$work")/backup.db")"
[ -s "$work/backup.db" ] && echo "  ok backup file" || { echo "  x no backup file"; problems=$((problems + 1)); }

step "doctor and terminal report"
expect "doctor" "database" "$(s doctor)"
s terminal >/dev/null && echo "  ok terminal" || { echo "  x sentri terminal failed"; problems=$((problems + 1)); }

if [ $network -eq 1 ]; then
    step "HTTPS download (TLS roots of this platform)"
    out=$(s add "https://example.com/" --category other)
    expect "fetched over HTTPS" "Example Domain" "$out"
    if printf '%s' "$out" | grep -q "Could not download"; then
        echo "  x the page was not downloaded"
        problems=$((problems + 1))
    fi
fi

if [ $problems -gt 0 ]; then
    echo "$problems problem(s)" >&2
    exit 1
fi
echo
echo "smoke test passed"
