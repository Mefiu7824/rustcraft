#!/usr/bin/env bash
set -Eeuo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

echo "=== [1/4] Linux Pioza client build ==="
"$SCRIPT_DIR/compile_linux_pioza.sh"

echo "=== [2/4] Windows Pioza client build ==="
"$SCRIPT_DIR/compile_windows_pioza.sh"

echo "=== [3/4] Linux x64 dedicated server -> dist/ ==="
"$SCRIPT_DIR/build_server.sh" x86_64-unknown-linux-gnu

echo "=== [4/4] Linux arm64 dedicated server -> dist/ ==="
"$SCRIPT_DIR/build_linux_arm64_server.sh"

echo "All Pioza client and dedicated server builds finished:"
echo "  Linux client:  target/pioza/linux/Linux.zip"
echo "  Windows client: target/pioza/windows/Windows.zip"
echo "  Server tarballs: dist/"
