#!/usr/bin/env bash
# Build the standalone cloudfile-cli for the host or a supported release target.
#
# Usage:
#   scripts/build-cli.sh [host|linux-musl|windows-gnu|android-aarch64|android-termux]
#
# Notes:
# - Android/Termux: run the "host" (or "android-termux") path directly inside
#   Termux with Rust installed (`pkg install rust` or rustup).
# - Android NDK cross compile requires ANDROID_NDK_HOME or ANDROID_NDK_ROOT
#   (or an installed SDK NDK under $ANDROID_HOME/ndk/*).
set -euo pipefail

target="${1:-host}"
cd "$(dirname "$0")/.."

echo "[cloudfile-cli] building target: $target"

case "$target" in
  host|android-termux)
    cargo build --release -p cloudfile-cli
    echo "[cloudfile-cli] artifact: target/release/cloudfile-cli"
    ;;
  linux-musl)
    rustup target add x86_64-unknown-linux-musl
    cargo build --release -p cloudfile-cli --target x86_64-unknown-linux-musl
    echo "[cloudfile-cli] artifact: target/x86_64-unknown-linux-musl/release/cloudfile-cli"
    ;;
  windows-gnu)
    rustup target add x86_64-pc-windows-gnu
    cargo build --release -p cloudfile-cli --target x86_64-pc-windows-gnu
    echo "[cloudfile-cli] artifact: target/x86_64-pc-windows-gnu/release/cloudfile-cli.exe"
    ;;
  android-aarch64)
    rustup target add aarch64-linux-android
    ndk="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
    if [ -z "$ndk" ]; then
      for candidate in "${ANDROID_HOME:-/nonexistent}"/ndk/*; do
        if [ -d "$candidate" ]; then
          ndk="$candidate"
        fi
      done
    fi
    if [ -z "$ndk" ] || [ ! -d "$ndk" ]; then
      echo "Android NDK not found; set ANDROID_NDK_HOME/ANDROID_NDK_ROOT or use Termux native build." >&2
      exit 1
    fi
    host_tag="$(uname | tr '[:upper:]' '[:lower:]')-x86_64"
    if [ "$(uname -m)" = "aarch64" ] || [ "$(uname -m)" = "arm64" ]; then
      host_tag="$(uname | tr '[:upper:]' '[:lower:]')-aarch64"
    fi
    toolchain="$ndk/toolchains/llvm/prebuilt/$host_tag/bin"
    if [ ! -d "$toolchain" ]; then
      echo "NDK LLVM toolchain not found at $toolchain" >&2
      exit 1
    fi
    export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$toolchain/aarch64-linux-android24-clang"
    export CC_aarch64_linux_android="$toolchain/aarch64-linux-android24-clang"
    export AR_aarch64_linux_android="$toolchain/llvm-ar"
    cargo build --release -p cloudfile-cli --target aarch64-linux-android
    echo "[cloudfile-cli] artifact: target/aarch64-linux-android/release/cloudfile-cli"
    ;;
  *)
    echo "unknown target: $target" >&2
    echo "supported: host, linux-musl, windows-gnu, android-aarch64, android-termux" >&2
    exit 2
    ;;
esac
