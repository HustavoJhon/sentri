#!/usr/bin/env bash
# Prints the environment that cross-compiles SENTRI for Android with the NDK
# (KEY=VALUE lines, ready for $GITHUB_ENV or `export $(...)`).
#
# Usage: scripts/android-env.sh <aarch64-linux-android|x86_64-linux-android> [api]
#
# The API level defaults to 24 (Android 7), the oldest Termux supports. The
# NDK is found through ANDROID_NDK_LATEST_HOME, ANDROID_NDK_HOME or
# ANDROID_NDK_ROOT (GitHub's Ubuntu runners set the first).
set -euo pipefail

target=${1:?usage: android-env.sh <target> [api]}
api=${2:-24}
ndk=${ANDROID_NDK_LATEST_HOME:-${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}}
[ -n "$ndk" ] && [ -d "$ndk" ] || { echo "no Android NDK found (set ANDROID_NDK_HOME)" >&2; exit 1; }
case "$(uname -s)" in
    Linux) host=linux-x86_64 ;;
    Darwin) host=darwin-x86_64 ;;
    *) echo "unsupported build host $(uname -s)" >&2; exit 1 ;;
esac
bin="$ndk/toolchains/llvm/prebuilt/$host/bin"
cc="$bin/$target$api-clang"
[ -x "$cc" ] || { echo "no $cc in the NDK" >&2; exit 1; }
upper=$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')
lower=$(printf '%s' "$target" | tr '-' '_')
echo "CARGO_TARGET_${upper}_LINKER=$cc"
echo "CC_${lower}=$cc"
echo "CXX_${lower}=$bin/$target$api-clang++"
echo "AR_${lower}=$bin/llvm-ar"
echo "RANLIB_${lower}=$bin/llvm-ranlib"
