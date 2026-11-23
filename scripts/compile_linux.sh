#!/usr/bin/env bash
set -Eeuo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"
source "$SCRIPT_DIR/cross_build.sh"

if ! command -v cargo &> /dev/null; then
    echo "==> Error: 'cargo' command not found. Please ensure Rust is installed."
    exit 1
fi

TARGET="x86_64-unknown-linux-gnu"
GLIBC_FLOOR="${RUSTCRAFT_GLIBC_VERSION:-2.31}"
NATIVE_BUILD="${RUSTCRAFT_NATIVE_BUILD:-0}"
BINARY_PATH="$PROJECT_ROOT/target/release/rustcraft"

if [ -n "${RUSTFLAGS:-}" ]; then
    export RUSTFLAGS="$RUSTFLAGS -C target-cpu=x86-64"
else
    export RUSTFLAGS="-C target-cpu=x86-64"
fi

mkdir -p "$(dirname "$BINARY_PATH")"

if [ "$NATIVE_BUILD" != "1" ] && cross_available; then
    CROSS_TARGET_DIR="$PROJECT_ROOT/target/cross-${TARGET}"
    export CARGO_TARGET_DIR="$CROSS_TARGET_DIR"
    echo "==> Building distro-agnostic Linux binary via 'cross' (${TARGET}, glibc 2.31 baseline)..."
    cross build --release --bin rustcraft --target "$TARGET"
    cp -f "$CROSS_TARGET_DIR/$TARGET/release/rustcraft" "$BINARY_PATH"
elif [ "$NATIVE_BUILD" != "1" ] && command -v cargo-zigbuild &> /dev/null && command -v zig &> /dev/null; then
    echo "==> Building distro-agnostic Linux binary via 'cargo-zigbuild' (${TARGET}.${GLIBC_FLOOR})..."
    cargo zigbuild --release --bin rustcraft --target "${TARGET}.${GLIBC_FLOOR}"
    cp -f "$PROJECT_ROOT/target/${TARGET}/release/rustcraft" "$BINARY_PATH"
else
    if [ "$NATIVE_BUILD" != "1" ]; then
        HOST_GLIBC="$(ldd --version 2>/dev/null | head -n 1 || echo "unknown")"
        echo "==> Warning: 'cross' (container) and 'cargo-zigbuild' not available." >&2
        echo "    Falling back to host toolchain ($HOST_GLIBC); binary may not run on older Debian releases." >&2
    fi
    echo "==> Compiling project in release mode (host toolchain)..."
    cargo build --release --bin rustcraft
fi

if [ -f "$BINARY_PATH" ]; then
    echo "--------------------------------------------------"
    echo " Success! Binary built successfully."
    echo -n " Size before stripping: "
    du -h "$BINARY_PATH" | awk '{print $1}'
    echo "--------------------------------------------------"

    strip_binary "$BINARY_PATH"
    echo -n " Size after stripping: "
    du -h "$BINARY_PATH" | awk '{print $1}'
    echo "--------------------------------------------------"

    report_glibc_compat "$BINARY_PATH"
    sync_canonical_binary "$TARGET" "rustcraft"

    echo "Done! Your binary is located at: $BINARY_PATH"
else
    echo "==> Error: Generated binary not found."
    exit 1
fi
