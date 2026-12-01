#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"

# ============================================================================
# One-command Android build + Wi-Fi OTA Auto-Update Server
# - With --apk (or if RustCraft.apk is missing): builds full APK (+ ADB install if plugged) + OTA server
# - Default: fast-compiles & strips librustcraft.so only + starts/updates OTA server
# ============================================================================

FORCE_APK=0
for arg in "$@"; do
    case "$arg" in
        --apk|--full)
            FORCE_APK=1
            ;;
        --help|-h)
            echo "Usage: ./scripts/ota_android.sh [--apk]"
            echo "  (default)   Fast-builds librustcraft.so only and starts OTA server"
            echo "  --apk       Build full signed RustCraft.apk first, then start OTA server"
            exit 0
            ;;
    esac
done

if [ "$FORCE_APK" -eq 1 ] || [ ! -f "RustCraft.apk" ]; then
    echo "==> Building full Android APK + launching OTA server..."
    exec "$SCRIPT_DIR/build_android.sh" --serve
else
    echo "==> Building fast Android OTA patch (librustcraft.so) + launching OTA server..."
    exec "$SCRIPT_DIR/build_android.sh" --fast --serve
fi
