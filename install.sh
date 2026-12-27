#!/bin/sh
# SENTRI installer.
#
#   curl -fsSL https://raw.githubusercontent.com/HustavoJhon/sentri/main/install.sh | sh
#   ./install.sh                 # from a clone of the repository
#   ./install.sh --help
#
# Installs the `sentri` binary for the current user (no root), puts its
# directory on PATH for bash, zsh or fish, and checks that it runs. Works on
# Linux, macOS and Android inside Termux (`pkg install curl`, then the same
# command); Windows has its own installer, install.ps1. It never
# touches SENTRI's configuration, database or cache unless asked to with an
# explicit --purge-* flag during --uninstall.
#
# POSIX sh; needs only uname, tar, mktemp and curl or wget, plus a SHA-256
# tool for published builds, or cargo and a C compiler to build from source.

set -u

SENTRI_REPO="HustavoJhon/sentri"
RELEASES_URL="${SENTRI_INSTALL_RELEASES_URL:-https://github.com/$SENTRI_REPO/releases}"
REPO_URL="${SENTRI_INSTALL_REPO_URL:-https://github.com/$SENTRI_REPO.git}"
MIN_RUST_MINOR=89 # rust-version in Cargo.toml (1.89)

# Exit codes (documented in docs/installation.md).
E_FAIL=1
E_USAGE=2
E_UNSUPPORTED=3
E_DOWNLOAD=4
E_CHECKSUM=5
E_BUILD=6
E_VERIFY=7
E_INTERRUPTED=130

# ---------------------------------------------------------------- options

opt_method=""         # auto | release | source
opt_tag=""            # release tag, e.g. v0.2.0 (default: latest)
opt_bin_dir=""
opt_source_dir=""
opt_modify_path=ask   # ask | 1 (--modify-path) | 0 (--no-modify-path)
opt_yes=0
opt_animation=1
opt_quiet=0
opt_color=auto
opt_uninstall=0
opt_update=0
opt_purge_config=0
opt_purge_data=0
opt_purge_cache=0

usage() {
    cat <<'EOF'
SENTRI installer

Usage: install.sh [options]

Install
  --method <auto|release|source>
                     auto (default): a published build when one exists for
                     this system, otherwise build from source. Run from a
                     clone with Rust installed, auto builds that clone.
  --tag <vX.Y.Z>     Published release to install (default: the latest).
  --bin-dir <dir>    Where to put `sentri` (default: ~/.local/bin; in
                     Termux $PREFIX/bin, which is already on PATH).
  --source-dir <dir> Build this checkout instead of cloning the repository.
  --update           Reinstall with the method and directory used last time.
  --modify-path      Add the directory to PATH in your shell's startup files
                     without asking. By default the installer asks first,
                     and without a terminal to ask in it changes nothing.
  --no-modify-path   Never edit shell startup files; print what to add.

Output
  --no-animation     Skip the intro animation (also SENTRI_NO_ANIMATION=1).
  --no-color         Plain text (also NO_COLOR=1).
  -q, --quiet        Only errors and the final result.

Uninstall
  --uninstall        Remove the binary, the PATH lines this installer added
                     and its install record. Keeps configuration, database
                     and cache unless one of these is also given:
  --purge-config     Also delete the configuration directory.
  --purge-data       Also delete the data directory (database, logs).
  --purge-cache      Also delete the cache directory (images).
  --purge            All three.
                     Deleting asks for confirmation first.
  -y, --yes          Confirm deleting without asking (for scripts).

  -h, --help         Show this help.

Environment: NO_COLOR, CI, SENTRI_NO_ANIMATION, SENTRI_INSTALL_FRAME_MS
(animation frame length, 0 draws only the last frame).
EOF
}

need_arg() {
    if [ $# -lt 2 ] || [ -z "$2" ]; then
        printf 'install.sh: %s needs a value (see --help)\n' "$1" >&2
        exit $E_USAGE
    fi
}

while [ $# -gt 0 ]; do
    case "$1" in
        --method) need_arg "$@"; opt_method="$2"; shift ;;
        --method=*) opt_method="${1#*=}" ;;
        --tag) need_arg "$@"; opt_tag="$2"; shift ;;
        --tag=*) opt_tag="${1#*=}" ;;
        --bin-dir) need_arg "$@"; opt_bin_dir="$2"; shift ;;
        --bin-dir=*) opt_bin_dir="${1#*=}" ;;
        --source-dir) need_arg "$@"; opt_source_dir="$2"; shift ;;
        --source-dir=*) opt_source_dir="${1#*=}" ;;
        --update) opt_update=1 ;;
        --modify-path) opt_modify_path=1 ;;
        --no-modify-path) opt_modify_path=0 ;;
        -y | --yes) opt_yes=1 ;;
        --no-animation) opt_animation=0 ;;
        --no-color) opt_color=never ;;
        -q | --quiet) opt_quiet=1 ;;
        --uninstall) opt_uninstall=1 ;;
        --purge-config) opt_purge_config=1 ;;
        --purge-data) opt_purge_data=1 ;;
        --purge-cache) opt_purge_cache=1 ;;
        --purge) opt_purge_config=1; opt_purge_data=1; opt_purge_cache=1 ;;
        -h | --help) usage; exit 0 ;;
        *)
            printf 'install.sh: unknown option %s (see --help)\n' "$1" >&2
            exit $E_USAGE
            ;;
    esac
    shift
done

case "$opt_method" in
    "" | auto | release | source) ;;
    *)
        printf 'install.sh: --method must be auto, release or source\n' >&2
        exit $E_USAGE
        ;;
esac
if [ $opt_uninstall -eq 0 ] && [ $((opt_purge_config + opt_purge_data + opt_purge_cache)) -gt 0 ]; then
    printf 'install.sh: --purge-* only works together with --uninstall\n' >&2
    exit $E_USAGE
fi
case "$opt_tag" in
    "" | v*) ;;
    *) opt_tag="v$opt_tag" ;;
esac

if [ -z "${HOME:-}" ]; then
    printf 'install.sh: HOME is not set\n' >&2
    exit $E_FAIL
fi

# ------------------------------------------------------------ terminal

# Test hook: treat stdout as a terminal.
is_tty=0
if [ -t 1 ] || [ "${SENTRI_INSTALL_FORCE_TTY:-}" = 1 ]; then
    is_tty=1
fi

use_color=0
case "$opt_color" in
    never) ;;
    auto)
        if [ $is_tty -eq 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != dumb ]; then
            use_color=1
        fi
        ;;
esac

is_ci=0
if [ -n "${CI:-}" ] && [ "${CI:-}" != false ] && [ "${CI:-}" != 0 ]; then
    is_ci=1
fi

use_unicode=0
case "${LC_ALL:-${LC_CTYPE:-${LANG:-}}}" in
    *UTF-8* | *utf-8* | *UTF8* | *utf8*) use_unicode=1 ;;
esac

# Gruvbox Dark, in truecolor, 256 colors or the basic 16.
C_RESET="" C_BOLD="" C_DIM="" C_FG="" C_GRAY="" C_BG2="" C_BG3="" C_RED=""
C_GREEN="" C_YELLOW="" C_BLUE="" C_AQUA="" C_ORANGE=""
if [ $use_color -eq 1 ]; then
    esc=$(printf '\033')
    C_RESET="$esc[0m" C_BOLD="$esc[1m" C_DIM="$esc[2m"
    case "${COLORTERM:-}" in
        truecolor | 24bit)
            rgb() { printf '%s[38;2;%s;%s;%sm' "$esc" "$1" "$2" "$3"; }
            C_FG=$(rgb 235 219 178) C_GRAY=$(rgb 146 131 116) C_BG2=$(rgb 80 73 69)
            C_BG3=$(rgb 102 92 84) C_RED=$(rgb 251 73 52) C_GREEN=$(rgb 184 187 38)
            C_YELLOW=$(rgb 250 189 47) C_BLUE=$(rgb 131 165 152) C_AQUA=$(rgb 142 192 124)
            C_ORANGE=$(rgb 254 128 25)
            ;;
        *)
            case "${TERM:-}" in
                *256color*)
                    c256() { printf '%s[38;5;%sm' "$esc" "$1"; }
                    C_FG=$(c256 223) C_GRAY=$(c256 245) C_BG2=$(c256 239) C_BG3=$(c256 241)
                    C_RED=$(c256 167) C_GREEN=$(c256 142) C_YELLOW=$(c256 214)
                    C_BLUE=$(c256 109) C_AQUA=$(c256 108) C_ORANGE=$(c256 208)
                    ;;
                *)
                    C_FG="$esc[37m" C_GRAY="$esc[90m" C_BG2="$esc[90m" C_BG3="$esc[90m"
                    C_RED="$esc[31m" C_GREEN="$esc[32m" C_YELLOW="$esc[33m"
                    C_BLUE="$esc[34m" C_AQUA="$esc[36m" C_ORANGE="$esc[33;1m"
                    ;;
            esac
            ;;
    esac
fi

if [ $use_unicode -eq 1 ]; then
    S_OK="✓" S_FAIL="✗" S_WARN="!" S_STEP="▸" S_DOT="·" S_ARROW="→"
else
    S_OK="ok" S_FAIL="x" S_WARN="!" S_STEP=">" S_DOT="-" S_ARROW="->"
fi

cursor_hidden=0
restore_terminal() {
    if [ $cursor_hidden -eq 1 ]; then
        printf '\033[?25h'
        cursor_hidden=0
    fi
    if [ $use_color -eq 1 ]; then
        printf '%s' "$C_RESET"
    fi
}

# --------------------------------------------------------------- output

say() { [ $opt_quiet -eq 1 ] || printf '%s\n' "$*"; }
blank() { [ $opt_quiet -eq 1 ] || printf '\n'; }

stage_no=0
STAGES=6
stage() {
    stage_no=$((stage_no + 1))
    [ $opt_quiet -eq 1 ] && return 0
    printf '\n%s%s%s %s[%d/%d]%s %s%s%s\n' "$C_ORANGE" "$S_STEP" "$C_RESET" \
        "$C_GRAY" "$stage_no" "$STAGES" "$C_RESET" "$C_BOLD$C_FG" "$1" "$C_RESET"
}

# A checked fact: `row ok|warn|fail|info <label> <value>`.
row() {
    [ $opt_quiet -eq 1 ] && [ "$1" != fail ] && return 0
    local mark color
    case "$1" in
        ok) mark=$S_OK color=$C_GREEN ;;
        warn) mark=$S_WARN color=$C_YELLOW ;;
        fail) mark=$S_FAIL color=$C_RED ;;
        *) mark=$S_DOT color=$C_GRAY ;;
    esac
    printf '  %s%-2s%s %s%-10s%s %s\n' "$color" "$mark" "$C_RESET" "$C_GRAY" "$2" "$C_RESET" "$3"
}

note() { [ $opt_quiet -eq 1 ] || printf '     %s%s%s\n' "$C_GRAY" "$*" "$C_RESET"; }

warn() { printf '  %s%s%s %s\n' "$C_YELLOW" "$S_WARN" "$C_RESET" "$*" >&2; }

# `die <code> <what failed> [how to fix…]`: never claims success.
die() {
    local code=$1
    shift
    restore_terminal
    printf '\n  %s%s %s%s\n' "$C_RED$C_BOLD" "$S_FAIL" "$1" "$C_RESET" >&2
    shift
    for fix in "$@"; do
        printf '    %s%s%s %s\n' "$C_YELLOW" "$S_ARROW" "$C_RESET" "$fix" >&2
    done
    if [ -n "$installed_bin" ]; then
        printf '\n  %sThe binary is installed at %s, but the step above failed.%s\n' \
            "$C_GRAY" "$(tilde "$installed_bin")" "$C_RESET" >&2
    else
        printf '\n  %sSENTRI was not installed or changed.%s\n' "$C_GRAY" "$C_RESET" >&2
    fi
    printf '  %sHelp: docs/installation.md#troubleshooting%s\n' "$C_GRAY" "$C_RESET" >&2
    exit "$code"
}

# ------------------------------------------------------- cleanup, signals

tmp_dir=""
staged_bin=""
installed_bin=""   # set once the new binary is in place
cleanup() {
    if [ -n "$staged_bin" ] && [ -f "$staged_bin" ]; then
        rm -f "$staged_bin"
    fi
    if [ -n "$tmp_dir" ] && [ -d "$tmp_dir" ]; then
        rm -rf "$tmp_dir"
    fi
}
hold_pid=""
on_signal() {
    trap - INT TERM HUP
    [ -n "$hold_pid" ] && kill "$hold_pid" 2>/dev/null
    cleanup
    restore_terminal
    if [ -n "$installed_bin" ]; then
        printf '\n  %s%s Interrupted.%s The binary is installed; run the installer again to finish setup.\n' \
            "$C_YELLOW" "$S_WARN" "$C_RESET" >&2
    else
        printf '\n  %s%s Interrupted.%s Nothing was installed or changed.\n' "$C_YELLOW" "$S_WARN" "$C_RESET" >&2
    fi
    exit $E_INTERRUPTED
}
trap cleanup EXIT
trap on_signal INT TERM HUP

# Test hook: wait here so a test can interrupt the installer mid-way.
test_hold() {
    if [ "${SENTRI_INSTALL_TEST_HOLD:-}" = "$1" ]; then
        sleep 30 &
        hold_pid=$!
        # Announced only now, so an interrupt can always stop the sleep.
        printf 'holding at %s\n' "$1" >&2
        wait $hold_pid 2>/dev/null
        hold_pid=""
    fi
}

make_tmp() {
    if [ -z "$tmp_dir" ]; then
        tmp_dir=$(mktemp -d 2>/dev/null || mktemp -d -t sentri-install) ||
            die $E_FAIL "Cannot create a temporary directory" "Check that \$TMPDIR (or /tmp) is writable."
    fi
}

# ------------------------------------------------------------ animation

terminal_cols() {
    local cols=""
    if [ -r /dev/tty ]; then
        cols=$(stty size 2>/dev/null </dev/tty | cut -d' ' -f2)
    fi
    [ -n "$cols" ] || cols=${COLUMNS:-80}
    printf '%s' "$cols"
}

# A radar sweeps the sky around an Observer Ward, signals light up as the
# beam passes them, and the name SENTRI is spelled out beside it. It is only
# a greeting: it runs before any work starts and stands for no progress.
intro_animation() {
    local frame_ms=${SENTRI_INSTALL_FRAME_MS:-45}
    case "$frame_ms" in
        *[!0-9]* | "") frame_ms=45 ;;
    esac
    [ "$frame_ms" -gt 200 ] && frame_ms=200
    printf '\033[?25l'
    cursor_hidden=1
    awk -v ms="$frame_ms" -v uni="$use_unicode" \
        -v rst="$C_RESET" -v bold="$C_BOLD" -v fg="$C_FG" -v gray="$C_GRAY" \
        -v bg2="$C_BG2" -v bg3="$C_BG3" -v green="$C_GREEN" -v aqua="$C_AQUA" \
        -v yellow="$C_YELLOW" -v orange="$C_ORANGE" -v blue="$C_BLUE" '
    function sleep_ms(n) { if (n > 0) system("sleep " sprintf("%.3f", n / 1000)) }
    # Is a cell at radius r (angle th) on the circle of radius c? One cell
    # thick whatever the direction, despite cells being taller than wide.
    function band(r, c, th) {
        w = (cos(th) < 0 ? -cos(th) : cos(th)) / ASPECT; h = sin(th) < 0 ? -sin(th) : sin(th)
        return (r - c < 0 ? c - r : r - c) <= (w > h ? w : h) / 2 + 0.04
    }
    function norm(a) { while (a < 0) a += 2 * PI; while (a >= 2 * PI) a -= 2 * PI; return a }
    BEGIN {
        PI = atan2(0, -1)
        W = 31; H = 13; CX = 15; CY = 6; R = 6; ASPECT = 2.35
        FRAMES = 30; STEP = 2 * PI / 17
        if (uni) {
            RING = "·"; INNER = "·"; HEAD = "●"; T1 = "•"; T2 = "·"; CROSS = "┼"
            BLIP_NEW = "◆"; BLIP = "◇"; EYE[0] = "·"; EYE[1] = "•"; EYE[2] = "◉"
        } else {
            RING = "."; INNER = "."; HEAD = "#"; T1 = "+"; T2 = "."; CROSS = "+"
            BLIP_NEW = "@"; BLIP = "o"; EYE[0] = "."; EYE[1] = "o"; EYE[2] = "@"
        }
        nb = split("0.7:4.2 1.9:2.8 2.8:5.1 4.0:3.6 5.3:4.6 3.4:1.9", B, " ")
        for (i = 1; i <= nb; i++) { split(B[i], p, ":"); BA[i] = p[1]; BR[i] = p[2] }
        name = "SENTRI"
        if (ms == 0) start = FRAMES - 1; else start = 0
        for (f = start; f < FRAMES; f++) {
            last = (f == FRAMES - 1)
            a = norm(f * STEP); swept = f * STEP
            out = ""
            for (y = 0; y < H; y++) {
                line = "  "
                for (x = 0; x < W; x++) {
                    dx = (x - CX) / ASPECT; dy = y - CY
                    r = sqrt(dx * dx + dy * dy)
                    th = norm(atan2(dy, dx))
                    behind = norm(a - th)
                    ch = " "; col = ""
                    if (y == CY && x == CX) {
                        e = (f < 5) ? 0 : (f < 10 ? 1 : 2)
                        ch = EYE[e]; col = (e == 2) ? bold orange : yellow
                    } else if (y == CY && (x == CX - 1 || x == CX + 1) && f >= 14) {
                        # The ward settles: (◉)
                        ch = (x < CX) ? "(" : ")"; col = orange
                    } else if (r <= R + 0.6) {
                        blip = 0
                        for (i = 1; i <= nb; i++) {
                            bx = CX + int(BR[i] * cos(BA[i]) * ASPECT + 0.5)
                            by = CY + int(BR[i] * sin(BA[i]) + 0.5)
                            if (x == bx && y == by && swept >= BA[i]) blip = i
                        }
                        if (blip) {
                            since = swept - BA[blip]
                            if (since < 1.2 && !last) { ch = BLIP_NEW; col = bold yellow }
                            else { ch = BLIP; col = orange }
                        } else if (!last && r > 0.5 && r < R - 0.3 && behind < 0.16) {
                            ch = HEAD; col = bold aqua
                        } else if (!last && r < R - 0.3 && behind < 0.45) {
                            ch = T1; col = green
                        } else if (!last && r < R - 0.3 && behind < 0.9) {
                            ch = T2; col = bg3
                        } else if (band(r, R, th)) {
                            ch = RING; col = (behind < 0.5 && !last) ? aqua : gray
                        } else if (band(r, R / 2, th) && x % 2 == 0) {
                            ch = INNER; col = bg2
                        } else if ((y == CY && x % 4 == 3) || (x == CX && y % 2 == 0)) {
                            ch = (uni ? "·" : "."); col = bg2
                        }
                    }
                    line = line (col == "" ? ch : col ch rst)
                }
                # The name, spelled out as the beam comes round.
                txt = ""
                if (y == 4) {
                    shown = f - 13; if (shown < 0) shown = 0; if (shown > 6) shown = 6
                    for (i = 1; i <= shown; i++)
                        txt = txt bold (i == shown && !last ? yellow : fg) substr(name, i, 1) rst " "
                } else if (y == 6 && f >= 20) {
                    txt = gray "observer ward " (uni ? "·" : "-") " opportunity radar" rst
                } else if (y == 8 && f >= 24) {
                    txt = aqua "installer" rst
                }
                out = out line "    " txt "\033[K\n"
            }
            if (f > start) printf "\033[%dA", H
            printf "%s", out
            fflush()
            if (!last) sleep_ms(ms)
        }
    }'
    local status=$?
    printf '\033[?25h'
    cursor_hidden=0
    return $status
}

welcome() {
    if [ $opt_quiet -eq 1 ]; then
        return 0
    fi
    local cols
    cols=$(terminal_cols)
    if [ $opt_animation -eq 1 ] && [ -z "${SENTRI_NO_ANIMATION:-}" ] && [ $is_tty -eq 1 ] &&
        [ $use_color -eq 1 ] && [ $is_ci -eq 0 ] && [ "${cols:-0}" -ge 72 ] 2>/dev/null &&
        command -v awk >/dev/null 2>&1; then
        printf '\n'
        intro_animation || return 0
    else
        printf '\n  %sS E N T R I%s  %sobserver ward %s opportunity radar %s installer%s\n' \
            "$C_BOLD$C_FG" "$C_RESET" "$C_GRAY" "$S_DOT" "$S_DOT" "$C_RESET"
    fi
}

# ------------------------------------------------------- system facts

os=""         # linux | macos | <other, lowercase>
arch=""       # x86_64 | aarch64 | <other>
target=""     # release target triple, empty when none is published
libc=""       # gnu | musl (Linux)

detect_platform() {
    local s m o
    s=${SENTRI_INSTALL_UNAME_S:-$(uname -s 2>/dev/null)}
    m=${SENTRI_INSTALL_UNAME_M:-$(uname -m 2>/dev/null)}
    # Termux reports a Linux kernel; only `uname -o` tells Android apart.
    if [ -n "${SENTRI_INSTALL_UNAME_S:-}" ]; then
        o=${SENTRI_INSTALL_UNAME_O:-}
    else
        o=$(uname -o 2>/dev/null)
    fi
    case "$s" in
        Linux) if [ "$o" = Android ]; then os=android; else os=linux; fi ;;
        Darwin) os=macos ;;
        "") os=unknown ;;
        *) os=$(printf '%s' "$s" | tr 'A-Z' 'a-z') ;;
    esac
    case "$m" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        "") arch=unknown ;;
        *) arch=$m ;;
    esac
    # An x86_64 shell under Rosetta on Apple silicon: use the native build.
    if [ "$os" = macos ] && [ "$arch" = x86_64 ] && [ -z "${SENTRI_INSTALL_UNAME_M:-}" ] &&
        [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
        arch=aarch64
    fi
    libc=""
    if [ "$os" = linux ]; then
        libc=${SENTRI_INSTALL_LIBC:-}
        if [ -z "$libc" ]; then
            if ldd --version 2>&1 | grep -qi musl; then libc=musl; else libc=gnu; fi
        fi
    fi
    target=""
    case "$os/$arch/$libc" in
        linux/x86_64/gnu) target=x86_64-unknown-linux-gnu ;;
        linux/aarch64/gnu) target=aarch64-unknown-linux-gnu ;;
        macos/x86_64/) target=x86_64-apple-darwin ;;
        macos/aarch64/) target=aarch64-apple-darwin ;;
        # Linked against Android's own libc (bionic), as Termux expects.
        android/aarch64/) target=aarch64-linux-android ;;
        android/x86_64/) target=x86_64-linux-android ;;
    esac
}

# Where `sentri` goes when nothing says otherwise. In Termux $PREFIX/bin is
# on PATH from the start, so no shell file needs to change.
default_bin_dir() {
    if [ "$os" = android ] && [ -n "${PREFIX:-}" ] && [ -d "$PREFIX/bin" ] && [ -w "$PREFIX/bin" ]; then
        printf '%s' "$PREFIX/bin"
    else
        printf '%s' "$HOME/.local/bin"
    fi
}

distro_id=""
detect_distro() {
    distro_id=""
    if [ "$os" = linux ] && [ -r "${SENTRI_INSTALL_OS_RELEASE:-/etc/os-release}" ]; then
        distro_id=$(. "${SENTRI_INSTALL_OS_RELEASE:-/etc/os-release}" 2>/dev/null &&
            printf '%s %s' "${ID:-}" "${ID_LIKE:-}")
    fi
}

# How to install a system package on this machine:
# `pkg_hint <arch> <debian> <fedora> <brew> [termux]` (termux defaults to debian).
pkg_hint() {
    case "$os" in
        macos) printf 'brew install %s' "$4" ;;
        android) printf 'pkg install %s' "${5:-$2}" ;;
        linux)
            case " $distro_id " in
                *" arch "*) printf 'sudo pacman -S --needed %s' "$1" ;;
                *" debian "* | *" ubuntu "*) printf 'sudo apt install %s' "$2" ;;
                *" fedora "* | *" rhel "*) printf 'sudo dnf install %s' "$3" ;;
                *" opensuse"* | *" suse "*) printf 'sudo zypper install %s' "$3" ;;
                *" alpine "*) printf 'sudo apk add %s' "$2" ;;
                *) printf "install '%s' with your package manager" "$2" ;;
            esac
            ;;
        *) printf "install '%s'" "$2" ;;
    esac
}

user_shell=""      # bash | zsh | fish | <other>
detect_shell() {
    local s=${SHELL:-}
    user_shell=${s##*/}
    [ -n "$user_shell" ] || user_shell=unknown
}

downloader=""
detect_downloader() {
    if command -v curl >/dev/null 2>&1; then
        downloader=curl
    elif command -v wget >/dev/null 2>&1; then
        downloader=wget
    else
        downloader=""
    fi
}

sha_tool=""
detect_sha_tool() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha_tool=sha256sum
    elif command -v shasum >/dev/null 2>&1; then
        sha_tool=shasum
    elif command -v openssl >/dev/null 2>&1; then
        sha_tool=openssl
    else
        sha_tool=""
    fi
}

sha256_of() {
    case "$sha_tool" in
        sha256sum) sha256sum "$1" | cut -d' ' -f1 ;;
        shasum) shasum -a 256 "$1" | cut -d' ' -f1 ;;
        openssl) openssl dgst -sha256 "$1" | sed 's/^.*= *//' ;;
        *) return 1 ;;
    esac
}

rust_version=""   # e.g. 1.91.0, empty without a working cargo
rust_ok=0
cargo_cmd=cargo   # the cargo that builds; rustup's when the one on PATH fails
rust_probe() {
    "$1" --version >/dev/null 2>&1 || return 1
    rust_version=$("$(dirname "$(command -v "$1")")/rustc" --version 2>/dev/null | cut -d' ' -f2)
    [ -n "$rust_version" ] || rust_version=$("$1" --version 2>/dev/null | cut -d' ' -f2)
    cargo_cmd=$1
}
detect_rust() {
    rust_version="" rust_ok=0 cargo_cmd=cargo
    # A version manager's shim (mise, asdf) can shadow a working rustup
    # toolchain with a `cargo` that refuses to run: fall back to rustup's.
    rust_probe cargo || rust_probe "${CARGO_HOME:-$HOME/.cargo}/bin/cargo" || return 0
    local major minor
    major=$(printf '%s' "$rust_version" | cut -d. -f1)
    minor=$(printf '%s' "$rust_version" | cut -d. -f2)
    case "$major$minor" in *[!0-9]* | "") return 0 ;; esac
    if [ "$major" -gt 1 ] || { [ "$major" -eq 1 ] && [ "$minor" -ge $MIN_RUST_MINOR ]; }; then
        rust_ok=1
    fi
}

c_compiler=""
detect_cc() {
    c_compiler=""
    for c in "${CC:-}" cc gcc clang; do
        if [ -n "$c" ] && command -v "$c" >/dev/null 2>&1; then
            c_compiler=$c
            return 0
        fi
    done
}

# Termux packages SENTRI relies on at run time (not only to install).
check_termux() {
    local certs="${PREFIX:-/data/data/com.termux/files/usr}/etc/tls/cert.pem"
    if [ -n "${SSL_CERT_FILE:-}" ] && [ -f "$SSL_CERT_FILE" ]; then
        row ok "certs" "$(tilde "$SSL_CERT_FILE") (SSL_CERT_FILE)"
    elif [ -f "$certs" ]; then
        row ok "certs" "$(tilde "$certs")"
    else
        row warn "certs" "no CA bundle; HTTPS will rely on Android's store"
        note "Install it: pkg install ca-certificates"
    fi
    if command -v termux-open-url >/dev/null 2>&1; then
        row ok "browser" "termux-open-url"
    else
        row warn "browser" "no termux-open-url: links are shown instead of opened"
        note "Install it: pkg install termux-tools"
    fi
}

# ------------------------------------------------------------ locations

# Same directories as the `directories` crate that SENTRI uses.
config_dir() {
    case "$os" in
        macos) printf '%s' "$HOME/Library/Application Support/sentri" ;;
        *) printf '%s' "${XDG_CONFIG_HOME:-$HOME/.config}/sentri" ;;
    esac
}
data_dir() {
    case "$os" in
        macos) printf '%s' "$HOME/Library/Application Support/sentri" ;;
        *) printf '%s' "${XDG_DATA_HOME:-$HOME/.local/share}/sentri" ;;
    esac
}
cache_dir() {
    case "$os" in
        macos) printf '%s' "$HOME/Library/Caches/sentri" ;;
        *) printf '%s' "${XDG_CACHE_HOME:-$HOME/.cache}/sentri" ;;
    esac
}
config_file() {
    if [ -n "${SENTRI_CONFIG:-}" ]; then
        printf '%s' "$SENTRI_CONFIG"
    else
        printf '%s/config.toml' "$(config_dir)"
    fi
}
receipt_file() { printf '%s/install.receipt' "$(data_dir)"; }

# `~/x` for display.
tilde() {
    case "$1" in
        "$HOME") printf '~' ;;
        "$HOME"/*) printf '~/%s' "${1#"$HOME"/}" ;;
        *) printf '%s' "$1" ;;
    esac
}

# A directory as it should appear in a shell file: `$HOME/x` when under HOME.
home_relative() {
    case "$1" in
        "$HOME"/*) printf '$HOME/%s' "${1#"$HOME"/}" ;;
        *) printf '%s' "$1" ;;
    esac
}

receipt_get() {
    local file
    file=$(receipt_file)
    [ -f "$file" ] || return 1
    sed -n "s/^$1=//p" "$file" | head -n 1
}

on_path() {
    case ":${PATH:-}:" in
        *":$1:"* | *":$1/:"*) return 0 ;;
    esac
    return 1
}

size_of() {
    du -sh "$1" 2>/dev/null | cut -f1
}

# --------------------------------------------------------------- PATH

MARK_BEGIN="# >>> sentri PATH >>>"
MARK_END="# <<< sentri PATH <<<"

# Startup files that put a directory on PATH for `user_shell`, one per line.
path_files_for_shell() {
    case "$1" in
        zsh) printf '%s\n' "${ZDOTDIR:-$HOME}/.zshrc" ;;
        bash)
            # Interactive shells read ~/.bashrc; login shells (macOS Terminal,
            # SSH, some display managers) read only the first of these that
            # exists, so the line goes there too.
            printf '%s\n' "$HOME/.bashrc"
            if [ -f "$HOME/.bash_profile" ]; then
                printf '%s\n' "$HOME/.bash_profile"
            elif [ -f "$HOME/.bash_login" ]; then
                printf '%s\n' "$HOME/.bash_login"
            elif [ "$os" = macos ]; then
                printf '%s\n' "$HOME/.bash_profile"
            else
                printf '%s\n' "$HOME/.profile"
            fi
            ;;
        fish) printf '%s\n' "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/sentri.fish" ;;
        *) ;;
    esac
}

path_block() {
    local dir
    dir=$(home_relative "$1")
    if [ "$2" = fish ]; then
        cat <<EOF
$MARK_BEGIN
# Added by the SENTRI installer; delete this file to undo.
if not contains -- "$dir" \$PATH
    set -gx PATH "$dir" \$PATH
end
$MARK_END
EOF
    else
        cat <<EOF
$MARK_BEGIN
# Added by the SENTRI installer; delete this block to undo.
case ":\${PATH}:" in
    *":$dir:"*) ;;
    *) export PATH="$dir:\$PATH" ;;
esac
$MARK_END
EOF
    fi
}

# The command that puts `dir` on PATH in the current session of `shell`.
path_now_command() {
    local dir
    dir=$(home_relative "$1")
    case "$2" in
        fish) printf 'fish_add_path -g "%s"' "$dir" ;;
        *) printf 'export PATH="%s:$PATH"' "$dir" ;;
    esac
}

# Does this file already put `dir` on PATH (our block or the user's own line)?
file_mentions_dir() {
    [ -f "$1" ] || return 1
    grep -qF "$MARK_BEGIN" "$1" && return 0
    local rel
    rel=$(home_relative "$2")
    local short
    short="~/${2#"$HOME"/}"
    grep -v '^[[:space:]]*#' "$1" | grep -i 'path' | grep -qF -e "$2" -e "$rel" -e "\${HOME}/${2#"$HOME"/}" -e "$short"
}

# Does any of these startup files (one per line) still lack the PATH line?
files_need_block() {
    local f old_ifs=$IFS
    if [ "$user_shell" = fish ] &&
        file_mentions_dir "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish" "$2"; then
        return 1
    fi
    IFS='
'
    for f in $1; do
        IFS=$old_ifs
        if ! file_mentions_dir "$f" "$2"; then
            return 0
        fi
    done
    IFS=$old_ifs
    return 1
}

# Startup files (one per line) as "~/.bashrc and ~/.profile".
tilde_list() {
    local f out="" n=0 old_ifs=$IFS list
    list=$(cat)
    IFS='
'
    for f in $list; do
        n=$((n + 1))
    done
    local i=0
    for f in $list; do
        i=$((i + 1))
        if [ $i -eq 1 ]; then
            out=$(tilde "$f")
        elif [ $i -eq $n ]; then
            out="$out and $(tilde "$f")"
        else
            out="$out, $(tilde "$f")"
        fi
    done
    IFS=$old_ifs
    printf '%s' "$out"
}

backup_file() {
    local stamp backup
    stamp=$(date +%Y%m%d%H%M%S)
    backup="$1.sentri-backup-$stamp"
    cp -p "$1" "$backup" || return 1
    printf '%s' "$backup"
}

# Questions go to the terminal even when the script itself is piped in
# (`curl ... | sh`). SENTRI_INSTALL_TTY lets the tests answer.
tty_in=${SENTRI_INSTALL_TTY:-/dev/tty}

# Is there a person at a terminal to ask? Never in CI.
can_ask() {
    [ -z "${CI:-}" ] && (: <"$tty_in") 2>/dev/null
}

# `ask <question> <default y|n>`: true when the answer is yes. Enter takes
# the default; end of input (Ctrl+D) is always no.
ask() {
    local hint="[Y/n]" answer=""
    [ "$2" = n ] && hint="[y/N]"
    # The question goes where the person will see it: stdout when that is
    # the terminal, otherwise straight to the terminal (`... | sh > log`).
    if [ -t 1 ] || [ ! -c "$tty_in" ]; then
        printf '  %s?%s %s %s ' "$C_YELLOW$C_BOLD" "$C_RESET" "$1" "$hint"
    else
        printf '  ? %s %s ' "$1" "$hint" >"$tty_in"
    fi
    if ! IFS= read -r answer <"$tty_in" && [ -z "$answer" ]; then
        return 1
    fi
    case "$answer" in
        "") [ "$2" = y ] ;;
        y | Y | yes | Yes | YES | s | S | si | sí) return 0 ;;
        *) return 1 ;;
    esac
}

path_changed_files=""
path_status=""     # on-path | configured | added | manual | skipped

# Make sure `dir` is on PATH in new terminals of the user's shell.
setup_path() {
    local dir=$1
    path_changed_files=""
    if on_path "$dir"; then
        path_status=on-path
        row ok "PATH" "$(tilde "$dir") is already on PATH; nothing to change"
        return 0
    fi
    local files
    files=$(path_files_for_shell "$user_shell")
    if [ -z "$files" ]; then
        path_status=manual
        row warn "PATH" "$(tilde "$dir") is not on PATH and '$user_shell' is not bash, zsh or fish"
        note "Add it in your shell's startup file, for example:"
        note "  $(path_now_command "$dir" sh)"
        return 0
    fi
    if [ "$opt_modify_path" != 1 ] && ! files_need_block "$files" "$dir"; then
        path_status=configured
        row ok "PATH" "your startup files already add $(tilde "$dir")"
        verify_path_in_new_shell "$dir"
        return 0
    fi
    local why=""
    case "$opt_modify_path" in
        0) why="--no-modify-path" ;;
        ask)
            if [ $opt_update -eq 1 ]; then
                why="updates never edit startup files"
            elif ! can_ask; then
                why="no terminal to ask for permission"
            elif ! ask "Add $(tilde "$dir") to PATH in $(printf '%s' "$files" | tilde_list)?" y; then
                why="you said no"
            fi
            ;;
    esac
    if [ -n "$why" ]; then
        path_status=skipped
        row warn "PATH" "$(tilde "$dir") is not on PATH; no file changed ($why)"
        note "To make it permanent, add these lines to $(printf '%s' "$files" | tilde_list):"
        [ $opt_quiet -eq 1 ] || path_block "$dir" "$user_shell" | sed 's/^/       /'
        note "Or run the installer again with --modify-path."
        return 0
    fi
    if [ "$user_shell" = fish ] &&
        file_mentions_dir "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish" "$dir"; then
        path_status=configured
        row ok "PATH" "~/.config/fish/config.fish already adds $(tilde "$dir")"
        verify_path_in_new_shell "$dir"
        return 0
    fi
    local any_added=0 failed=0
    # Not a pipeline: the loop must update variables in this shell.
    local old_ifs=$IFS
    IFS='
'
    for f in $files; do
        IFS=$old_ifs
        if file_mentions_dir "$f" "$dir"; then
            row ok "PATH" "$(tilde "$f") already adds $(tilde "$dir")"
            continue
        fi
        local backup=""
        if [ -f "$f" ]; then
            if ! backup=$(backup_file "$f"); then
                row fail "PATH" "cannot back up $(tilde "$f"); left unchanged"
                failed=1
                continue
            fi
        else
            mkdir -p "$(dirname "$f")" 2>/dev/null
        fi
        if { [ -s "$f" ] && printf '\n'; path_block "$dir" "$user_shell"; } >>"$f" 2>/dev/null; then
            any_added=1
            path_changed_files="$path_changed_files$f:"
            row ok "PATH" "added $(tilde "$dir") to $(tilde "$f")"
            [ -n "$backup" ] && note "backup: $(tilde "$backup")"
        else
            row fail "PATH" "cannot write $(tilde "$f")"
            [ -n "$backup" ] && rm -f "$backup"
            failed=1
        fi
    done
    IFS=$old_ifs
    if [ $failed -eq 1 ]; then
        path_status=manual
        note "Add this to your shell's startup file yourself:"
        path_block "$dir" "$user_shell" | sed 's/^/       /'
    elif [ $any_added -eq 1 ]; then
        path_status=added
    else
        path_status=configured
    fi
    verify_path_in_new_shell "$dir"
}

# Start the user's shell the way a new terminal would and ask for its PATH.
verify_path_in_new_shell() {
    local dir=$1 shell_bin out=""
    [ "$path_status" = added ] || [ "$path_status" = configured ] || return 0
    shell_bin=$(command -v "$user_shell" 2>/dev/null) || shell_bin=""
    if [ -z "$shell_bin" ]; then
        note "Could not start $user_shell to check; open a new terminal and run: sentri --version"
        return 0
    fi
    # An interactive shell tries to take over the terminal and would stop
    # (SIGTTOU) behind `timeout`; run it in a new session with no terminal.
    local detach=""
    if command -v setsid >/dev/null 2>&1; then
        detach="setsid -w"
    elif [ -t 0 ] || [ -t 1 ] || [ -t 2 ] || [ -r /dev/tty ] 2>/dev/null; then
        note "Open a new terminal and run: sentri --version"
        return 0
    fi
    local runner=""
    command -v timeout >/dev/null 2>&1 && runner="timeout 10"
    # A marker keeps startup-file chatter apart from PATH.
    case "$user_shell" in
        fish) out=$($detach $runner "$shell_bin" -c 'printf "\n:%s:\n" (string join : $PATH)' \
            </dev/null 2>/dev/null) ;;
        *) out=$($detach $runner "$shell_bin" -ic 'printf "\n:%s:\n" "$PATH"' </dev/null 2>/dev/null) ;;
    esac
    case "$out" in
        *":$dir:"*) row ok "PATH" "a new $user_shell session finds $(tilde "$dir")" ;;
        *) note "Could not confirm it from a new $user_shell session; open a new terminal and run: sentri --version" ;;
    esac
}

# Remove the block this installer added (keeps a backup).
remove_path_block() {
    local f=$1
    [ -f "$f" ] && grep -qF "$MARK_BEGIN" "$f" || return 1
    case "$f" in
        */fish/conf.d/sentri.fish)
            rm -f "$f" && row ok "PATH" "removed $(tilde "$f")"
            return 0
            ;;
    esac
    local backup tmp
    backup=$(backup_file "$f") || {
        row fail "PATH" "cannot back up $(tilde "$f"); left unchanged"
        return 1
    }
    tmp="$f.sentri-tmp.$$"
    # Drops the block and the blank line the installer put before it.
    awk -v b="$MARK_BEGIN" -v e="$MARK_END" '
        $0 == b { skip = 1; blank = 0; next }
        skip { if ($0 == e) skip = 0; next }
        $0 == "" { if (blank) print ""; blank = 1; next }
        { if (blank) print ""; blank = 0; print }
        END { if (blank) print "" }
    ' "$f" >"$tmp" && cat "$tmp" >"$f" && rm -f "$tmp" || {
        rm -f "$tmp"
        row fail "PATH" "cannot edit $(tilde "$f")"
        return 1
    }
    row ok "PATH" "removed SENTRI lines from $(tilde "$f")"
    note "backup: $(tilde "$backup")"
}

# ------------------------------------------------------------ install

# The directory holding a SENTRI checkout: --source-dir, or this script's.
checkout_dir() {
    if [ -n "$opt_source_dir" ]; then
        printf '%s' "$opt_source_dir"
        return 0
    fi
    case "$0" in
        */install.sh | install.sh)
            local d
            d=$(cd "$(dirname "$0")" 2>/dev/null && pwd) || return 1
            if [ -f "$d/Cargo.toml" ] && [ -f "$d/crates/sentri-cli/Cargo.toml" ]; then
                printf '%s' "$d"
                return 0
            fi
            ;;
    esac
    return 1
}

download() {
    case "$downloader" in
        curl) curl --proto '=https,file' --tlsv1.2 -fsSL --retry 2 -o "$2" "$1" 2>/dev/null ;;
        wget) wget -q -O "$2" "$1" 2>/dev/null ;;
        *) return 1 ;;
    esac
}

release_url() {
    if [ -n "$opt_tag" ]; then
        printf '%s/download/%s/%s' "$RELEASES_URL" "$opt_tag" "$1"
    else
        printf '%s/latest/download/%s' "$RELEASES_URL" "$1"
    fi
}

# Downloads, verifies and unpacks a published build into $tmp_dir.
# Returns 10 when no build is published (so auto can fall back).
fetch_release() {
    local archive="sentri-$target.tar.gz" label
    label=${opt_tag:-latest}
    make_tmp
    row info "release" "$label for $target"
    if [ -n "${SENTRI_INSTALL_RELEASES_URL:-}" ]; then
        row warn "source" "$RELEASES_URL, not the official releases (SENTRI_INSTALL_RELEASES_URL)"
    fi
    if ! download "$(release_url SHA256SUMS)" "$tmp_dir/SHA256SUMS"; then
        return 10
    fi
    if ! download "$(release_url "$archive")" "$tmp_dir/$archive"; then
        die $E_DOWNLOAD "Could not download $archive ($label)" \
            "The release lists checksums but the archive failed to download; retry later." \
            "Or build from source: install.sh --method source"
    fi
    test_hold downloaded
    local expected actual
    expected=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1; exit }' "$tmp_dir/SHA256SUMS")
    if [ -z "$expected" ]; then
        die $E_CHECKSUM "SHA256SUMS of $label has no entry for $archive" \
            "Refusing to install a file that cannot be verified."
    fi
    actual=$(sha256_of "$tmp_dir/$archive") || die $E_CHECKSUM "Cannot compute a SHA-256 checksum"
    if [ "$expected" != "$actual" ]; then
        die $E_CHECKSUM "Checksum mismatch for $archive" \
            "expected $expected" "got      $actual" \
            "The download is corrupt or was altered; nothing was installed."
    fi
    row ok "checksum" "SHA-256 matches ($sha_tool)"
    mkdir -p "$tmp_dir/unpacked"
    tar -xzf "$tmp_dir/$archive" -C "$tmp_dir/unpacked" 2>/dev/null ||
        die $E_DOWNLOAD "Cannot unpack $archive" "The archive is damaged; retry the installation."
    built_bin=$(find "$tmp_dir/unpacked" -type f -name sentri | head -n 1)
    [ -n "$built_bin" ] || die $E_DOWNLOAD "$archive does not contain a sentri binary"
    chmod +x "$built_bin"
    install_source="$label"
    return 0
}

# Builds `sentri` from a checkout (cloning the repository when needed).
build_from_source() {
    local dir
    if [ $rust_ok -eq 0 ]; then
        if [ -z "$rust_version" ]; then
            die $E_BUILD "Building from source needs Rust, which is not installed" \
                "Install it from https://rustup.rs (or: $(pkg_hint rustup rustup rust rustup rust))," \
                "then run this installer again."
        fi
        die $E_BUILD "Rust $rust_version is too old; SENTRI needs 1.$MIN_RUST_MINOR or newer" \
            "Update it: rustup update stable"
    fi
    if [ -z "$c_compiler" ]; then
        die $E_BUILD "Building from source needs a C compiler (SQLite is compiled in)" \
            "Install one: $(pkg_hint base-devel build-essential gcc 'xcode-select --install' clang)"
    fi
    if dir=$(checkout_dir); then
        [ -f "$dir/crates/sentri-cli/Cargo.toml" ] ||
            die $E_USAGE "$dir is not a SENTRI checkout" "Pass the directory that holds SENTRI's Cargo.toml."
        install_source="$dir"
    else
        command -v git >/dev/null 2>&1 ||
            die $E_BUILD "Cloning the source needs git" "Install it: $(pkg_hint git git git git)"
        make_tmp
        row info "clone" "$REPO_URL ${opt_tag:+($opt_tag)}"
        if [ -n "$opt_tag" ]; then
            git clone -q --depth 1 --branch "$opt_tag" "$REPO_URL" "$tmp_dir/src" ||
                die $E_DOWNLOAD "git clone failed" "Check your connection and that $opt_tag exists."
        else
            git clone -q --depth 1 "$REPO_URL" "$tmp_dir/src" ||
                die $E_DOWNLOAD "git clone failed" "Check your connection and try again."
        fi
        dir="$tmp_dir/src"
        install_source="$REPO_URL"
    fi
    # Before building: the checkout may move on meanwhile.
    install_commit=$(git -C "$dir" rev-parse HEAD 2>/dev/null) || install_commit=""
    row info "build" "cargo build --release --locked (Rust $rust_version) in $(tilde "$dir")"
    note "Cargo's own output follows; the first build takes a few minutes."
    test_hold building
    local quiet_flag=""
    [ $opt_quiet -eq 1 ] && quiet_flag="--quiet"
    # shellcheck disable=SC2086
    if ! (cd "$dir" && "$cargo_cmd" build --release --locked -p sentri-cli $quiet_flag); then
        die $E_BUILD "cargo build failed" \
            "Read the first 'error' line above." \
            "If dependencies changed, update Rust (rustup update) and retry." \
            "Report it at https://github.com/$SENTRI_REPO/issues"
    fi
    local target_dir=${CARGO_TARGET_DIR:-$dir/target}
    built_bin="$target_dir/release/sentri"
    [ -x "$built_bin" ] || die $E_BUILD "cargo finished but $built_bin is missing"
    row ok "build" "compiled $(tilde "$built_bin")"
}

write_receipt() {
    local file dir
    file=$(receipt_file)
    dir=$(dirname "$file")
    if [ ! -d "$dir" ]; then
        mkdir -p "$dir" 2>/dev/null && chmod 700 "$dir" 2>/dev/null
    fi
    {
        printf '# Written by the SENTRI installer. `sentri doctor` reads it.\n'
        printf 'method=%s\n' "$1"
        printf 'version=%s\n' "$2"
        printf 'bin=%s\n' "$3"
        printf 'target=%s\n' "${target:-}"
        printf 'source=%s\n' "$install_source"
        printf 'commit=%s\n' "$install_commit"
        printf 'path_files=%s\n' "$path_changed_files"
        printf 'installed_at=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    } >"$file.tmp" 2>/dev/null && mv "$file.tmp" "$file" 2>/dev/null
}

run_install() {
    built_bin=""
    install_source=""
    install_commit=""

    # ---- 2. system check
    stage "System check"
    detect_platform
    detect_distro
    detect_shell
    detect_downloader
    detect_sha_tool
    detect_rust
    detect_cc

    local platform="$os $arch"
    [ -n "$libc" ] && platform="$platform ($libc)"
    [ "$os" = android ] && platform="$platform (Termux)"
    if [ -n "$target" ]; then
        row ok "system" "$platform"
    else
        row warn "system" "$platform: no published build, only building from source"
    fi
    [ "$os" = android ] && check_termux
    case "$user_shell" in
        bash | zsh | fish) row ok "shell" "$user_shell" ;;
        *) row warn "shell" "$user_shell (PATH will be explained, not configured)" ;;
    esac
    if [ -n "$downloader" ]; then row ok "download" "$downloader"; else row warn "download" "neither curl nor wget"; fi
    if [ -n "$sha_tool" ]; then row ok "checksum" "$sha_tool"; else row warn "checksum" "no sha256sum, shasum or openssl"; fi
    if [ $rust_ok -eq 1 ]; then
        row ok "rust" "$rust_version (only needed to build from source)"
    elif [ -n "$rust_version" ]; then
        row warn "rust" "$rust_version, older than 1.$MIN_RUST_MINOR (only needed to build from source)"
    else
        row info "rust" "not installed (only needed to build from source)"
    fi

    # Install directory and method: flags, else the previous install, else defaults.
    local prev_method prev_bin
    prev_method=$(receipt_get method 2>/dev/null) || prev_method=""
    prev_bin=$(receipt_get bin 2>/dev/null) || prev_bin=""
    if [ $opt_update -eq 1 ] && [ -z "$prev_method" ]; then
        die $E_USAGE "--update found no previous installation made by this installer" \
            "Run the installer without --update to install SENTRI."
    fi
    local bin_dir=${opt_bin_dir:-}
    if [ -z "$bin_dir" ] && [ -n "$prev_bin" ]; then
        bin_dir=$(dirname "$prev_bin")
    fi
    [ -n "$bin_dir" ] || bin_dir=$(default_bin_dir)
    case "$bin_dir" in
        /*) ;;
        *) bin_dir="$(pwd)/$bin_dir" ;;
    esac
    local method=${opt_method:-}
    if [ -z "$method" ] && [ $opt_update -eq 1 ]; then
        method=$prev_method
    fi
    [ -n "$method" ] || method=auto
    if [ "$method" = auto ]; then
        if checkout_dir >/dev/null && [ $rust_ok -eq 1 ]; then
            method=source
        fi
    fi

    # ---- 3. install
    stage "Installation"
    case "$method" in
        release | auto)
            if [ -z "$target" ]; then
                [ "$method" = release ] && die $E_UNSUPPORTED "No published build for $platform" \
                    "Build from source instead: install.sh --method source"
                method=source
            elif [ -z "$downloader" ] || [ -z "$sha_tool" ]; then
                [ "$method" = release ] && die $E_FAIL "Installing a published build needs curl or wget and a SHA-256 tool" \
                    "Install them: $(pkg_hint curl curl curl curl) (sha256sum comes with coreutils)"
                method=source
            else
                local rc=0
                fetch_release || rc=$?
                if [ $rc -eq 10 ]; then
                    if [ "$method" = release ]; then
                        die $E_DOWNLOAD "No published build found (${opt_tag:-latest}) at $RELEASES_URL" \
                            "Check the tag, your connection, or build from source: install.sh --method source"
                    fi
                    row info "release" "none published for ${opt_tag:-latest}; building from source instead"
                    method=source
                else
                    method=release
                fi
            fi
            ;;
    esac
    [ "$method" = source ] && build_from_source

    # Stage the new binary next to its destination, check it runs, then swap
    # it in: a failure never leaves a broken or missing `sentri` behind.
    mkdir -p "$bin_dir" 2>/dev/null ||
        die $E_FAIL "Cannot create $(tilde "$bin_dir")" "Choose another directory: --bin-dir <dir>"
    [ -w "$bin_dir" ] ||
        die $E_FAIL "$(tilde "$bin_dir") is not writable" "Choose a directory you own: --bin-dir <dir>"
    local dest="$bin_dir/sentri" previous=""
    if [ -x "$dest" ]; then
        previous=$("$dest" --version 2>/dev/null | head -n 1)
    fi
    staged_bin="$bin_dir/.sentri.new.$$"
    cp "$built_bin" "$staged_bin" && chmod 755 "$staged_bin" ||
        die $E_FAIL "Cannot copy the binary to $(tilde "$bin_dir")"

    # ---- 5 (early). verification of the staged binary
    local version_line
    version_line=$("$staged_bin" --version 2>&1 | head -n 1)
    case "$version_line" in
        "sentri "*) ;;
        *)
            die $E_VERIFY "The new binary does not run on this system" \
                "It printed: ${version_line:-nothing}" \
                "Try building from source: install.sh --method source"
            ;;
    esac
    test_hold staged
    mv -f "$staged_bin" "$dest" || die $E_FAIL "Cannot move the binary into $(tilde "$bin_dir")"
    staged_bin=""
    installed_bin=$dest
    if [ -n "$previous" ] && [ "$previous" != "$version_line" ]; then
        row ok "installed" "$(tilde "$dest") ($previous $S_ARROW ${version_line#sentri })"
    elif [ -n "$previous" ]; then
        row ok "installed" "$(tilde "$dest") (reinstalled ${version_line#sentri })"
    else
        row ok "installed" "$(tilde "$dest")"
    fi

    # ---- 4. PATH
    stage "PATH setup"
    setup_path "$bin_dir"

    # ---- 5. verification
    stage "Verification"
    local check
    check=$("$dest" --version 2>&1 | head -n 1)
    case "$check" in
        "sentri "*) row ok "version" "$check" ;;
        *) die $E_VERIFY "$(tilde "$dest") does not run" "It printed: ${check:-nothing}" ;;
    esac
    if "$dest" --help >/dev/null 2>&1; then
        row ok "runs" "sentri --help answers"
    else
        die $E_VERIFY "sentri --help failed" "Run $(tilde "$dest") --help to see the error."
    fi
    local found
    found=$(command -v sentri 2>/dev/null) || found=""
    if [ -n "$found" ] && [ "$found" != "$dest" ] && on_path "$bin_dir"; then
        row warn "shadowed" "'sentri' runs $(tilde "$found") first, not the new one"
        note "Remove it (if it came from cargo: cargo uninstall sentri-cli) or put $(tilde "$bin_dir") earlier in PATH."
    elif [ -n "$found" ] && [ "$found" != "$dest" ]; then
        row warn "other" "another sentri is on PATH: $(tilde "$found")"
        note "After the PATH change, new terminals may still run that one first; check with: sentri doctor"
    fi

    write_receipt "$method" "${check#sentri }" "$dest" ||
        warn "Could not write the install record $(tilde "$(receipt_file)"); sentri doctor will know less."

    # ---- 6. first launch
    stage "First launch"
    first_launch "$dest" "$bin_dir" "${check#sentri }"
}

first_launch() {
    local dest=$1 bin_dir=$2 version=$3 cfg db
    cfg=$(config_file)
    db="$(data_dir)/sentri.db"
    if [ -f "$cfg" ]; then
        row ok "config" "existing configuration kept: $(tilde "$cfg")"
    else
        row info "config" "none yet; the first run opens the setup wizard"
    fi
    if [ -f "$db" ]; then
        row ok "data" "existing database kept: $(tilde "$db") ($(size_of "$db"))"
    fi

    if [ $opt_quiet -eq 1 ]; then
        printf 'sentri %s installed at %s\n' "$version" "$dest"
        if [ "$path_status" = skipped ]; then
            printf '%s is not on PATH; add it (or run: %s), then run: sentri\n' \
                "$(tilde "$bin_dir")" "$(path_now_command "$bin_dir" "$user_shell")"
        elif [ "$path_status" = added ] || [ "$path_status" = manual ]; then
            printf 'Open a new terminal (or run: %s), then run: sentri\n' "$(path_now_command "$bin_dir" "$user_shell")"
        fi
        return 0
    fi
    blank
    printf '  %s%s SENTRI %s is ready.%s\n' "$C_GREEN$C_BOLD" "$S_OK" "$version" "$C_RESET"
    blank
    case "$path_status" in
        skipped)
            say "  $(tilde "$bin_dir") is not on PATH yet (see the PATH step above)."
            say "  To use SENTRI in this terminal now, run:"
            blank
            printf '     %s%s%s\n' "$C_AQUA" "$(path_now_command "$bin_dir" "$user_shell")" "$C_RESET"
            blank
            say "  Then start SENTRI:"
            ;;
        added | manual)
            say "  This terminal started before the PATH change. Either open a new"
            say "  terminal, or run this here:"
            blank
            printf '     %s%s%s\n' "$C_AQUA" "$(path_now_command "$bin_dir" "$user_shell")" "$C_RESET"
            blank
            say "  Then start SENTRI:"
            ;;
        *) say "  Start SENTRI:" ;;
    esac
    blank
    if [ -f "$cfg" ]; then
        printf '     %ssentri%s              %sopen the radar%s\n' "$C_AQUA$C_BOLD" "$C_RESET" "$C_GRAY" "$C_RESET"
        printf '     %ssentri onboarding%s   %sreopen the setup wizard next time%s\n' "$C_AQUA" "$C_RESET" "$C_GRAY" "$C_RESET"
    else
        printf '     %ssentri%s              %sopen the radar; the first run walks you through setup%s\n' \
            "$C_AQUA$C_BOLD" "$C_RESET" "$C_GRAY" "$C_RESET"
    fi
    printf '     %ssentri doctor%s       %scheck this installation%s\n' "$C_AQUA" "$C_RESET" "$C_GRAY" "$C_RESET"
    printf '     %ssentri --help%s       %sall commands%s\n' "$C_AQUA" "$C_RESET" "$C_GRAY" "$C_RESET"
    blank
}

# ----------------------------------------------------------- uninstall

# Deleting personal data needs an explicit yes: asked at the terminal, or
# --yes. Without either nothing is removed at all.
confirm_purge() {
    [ $((opt_purge_config + opt_purge_data + opt_purge_cache)) -gt 0 ] || return 0
    local cfg data cache doomed=""
    cfg=$(config_dir) data=$(data_dir) cache=$(cache_dir)
    # One line per thing deleted, matching what run_uninstall removes.
    if [ "$cfg" = "$data" ]; then
        # macOS keeps configuration and data in one directory.
        if [ $opt_purge_config -eq 1 ] && [ $opt_purge_data -eq 1 ]; then
            [ -d "$cfg" ] && doomed="$cfg
"
        elif [ $opt_purge_config -eq 1 ]; then
            [ -f "$cfg/config.toml" ] && doomed="$cfg/config.toml
"
        elif [ $opt_purge_data -eq 1 ]; then
            [ -d "$data" ] && doomed="$data (all but config.toml)
"
        fi
    else
        [ $opt_purge_config -eq 1 ] && [ -d "$cfg" ] && doomed="$cfg
"
        [ $opt_purge_data -eq 1 ] && [ -d "$data" ] && doomed="$doomed$data
"
    fi
    [ $opt_purge_cache -eq 1 ] && [ -d "$cache" ] && doomed="$doomed$cache
"
    if [ -z "$doomed" ]; then
        row info "purge" "nothing to delete: no configuration, data or cache found"
        return 0
    fi
    row warn "purge" "this deletes, for good:"
    printf '%s' "$doomed" | while IFS= read -r f; do
        note "  $(tilde "${f% (all but config.toml)}") ($(size_of "${f% (all but config.toml)}"))${f#"${f% (all but config.toml)}"}"
    done
    note "Your saved opportunities, calendar entries and settings live there."
    [ $opt_yes -eq 1 ] && return 0
    if ! can_ask; then
        die $E_USAGE "Not deleting personal data without confirmation" \
            "Run it in a terminal to be asked, or add --yes to confirm."
    fi
    if ! ask "Delete these permanently?" n; then
        blank
        printf '  %s%s Cancelled.%s Nothing was removed.\n' "$C_YELLOW" "$S_WARN" "$C_RESET"
        exit 0
    fi
}

run_uninstall() {
    STAGES=2
    stage "Find the installation"
    detect_platform
    detect_shell
    local bin path_files
    bin=$(receipt_get bin 2>/dev/null) || bin=""
    path_files=$(receipt_get path_files 2>/dev/null) || path_files=""
    [ -n "$bin" ] || bin="${opt_bin_dir:-$(default_bin_dir)}/sentri"
    local method
    method=$(receipt_get method 2>/dev/null) || method=""
    if [ -n "$method" ]; then
        row ok "found" "$(tilde "$bin") (installed from $method)"
    elif [ -e "$bin" ]; then
        row info "found" "$(tilde "$bin") (no install record)"
    else
        row info "binary" "not at $(tilde "$bin")"
        if [ -x "$HOME/.cargo/bin/sentri" ]; then
            note "$(tilde "$HOME/.cargo/bin/sentri") was installed by cargo; remove it with: cargo uninstall sentri-cli"
        fi
    fi

    confirm_purge

    stage "Remove"
    if [ -e "$bin" ]; then
        case "$("$bin" --version 2>/dev/null)" in
            "sentri "*) rm -f "$bin" && row ok "binary" "removed $(tilde "$bin")" ||
                die $E_FAIL "Cannot remove $(tilde "$bin")" ;;
            *) row warn "binary" "$(tilde "$bin") does not look like SENTRI; left in place" ;;
        esac
    fi
    # The files recorded at install time, plus any other file holding our block.
    local candidates f
    candidates=$(printf '%s' "$path_files" | tr ':' '\n')
    for s in bash zsh fish; do
        candidates="$candidates
$(path_files_for_shell "$s")"
    done
    candidates="$candidates
$HOME/.profile
$HOME/.bash_profile
$HOME/.bash_login"
    local seen="" removed=0 old_ifs=$IFS
    IFS='
'
    for f in $candidates; do
        IFS=$old_ifs
        [ -n "$f" ] || continue
        case "$seen" in *"|$f|"*) continue ;; esac
        seen="$seen|$f|"
        remove_path_block "$f" && removed=1
    done
    IFS=$old_ifs
    [ $removed -eq 1 ] || row info "PATH" "no lines added by this installer"
    rm -f "$(receipt_file)" 2>/dev/null

    local cfg data cache
    cfg=$(config_dir) data=$(data_dir) cache=$(cache_dir)
    purge_dir() {
        # `purge_dir <flag> <label> <dir>`
        if [ ! -d "$3" ]; then
            return 0
        fi
        if [ "$1" -eq 1 ]; then
            rm -rf "$3" && row ok "$2" "deleted $(tilde "$3")" || row fail "$2" "cannot delete $(tilde "$3")"
        else
            row info "$2" "kept $(tilde "$3") ($(size_of "$3"))"
        fi
    }
    if [ "$cfg" = "$data" ] && [ -d "$cfg" ]; then
        # macOS keeps configuration and data in one directory.
        if [ $opt_purge_config -eq 1 ] && [ $opt_purge_data -eq 1 ]; then
            purge_dir 1 "config" "$cfg"
        elif [ $opt_purge_config -eq 1 ]; then
            rm -f "$cfg/config.toml" && row ok "config" "deleted $(tilde "$cfg/config.toml")"
            row info "data" "kept $(tilde "$data") ($(size_of "$data"))"
        elif [ $opt_purge_data -eq 1 ]; then
            find "$data" -mindepth 1 -maxdepth 1 ! -name config.toml -exec rm -rf {} + &&
                row ok "data" "deleted everything in $(tilde "$data") except config.toml"
        else
            purge_dir 0 "config+data" "$cfg"
        fi
    else
        purge_dir $opt_purge_config "config" "$cfg"
        purge_dir $opt_purge_data "data" "$data"
    fi
    purge_dir $opt_purge_cache "cache" "$cache"
    if [ $((opt_purge_config + opt_purge_data + opt_purge_cache)) -eq 0 ]; then
        note "Your configuration and data are kept. To delete them too: install.sh --uninstall --purge"
    fi
    note "A database moved elsewhere with \`database = ...\` in config.toml is never touched."
    blank
    printf '  %s%s SENTRI was uninstalled.%s\n' "$C_GREEN" "$S_OK" "$C_RESET"
}

# ---------------------------------------------------------------- main

main() {
    if [ $opt_uninstall -eq 1 ]; then
        run_uninstall
        return 0
    fi
    stage "Welcome"
    welcome
    run_install
}

main
