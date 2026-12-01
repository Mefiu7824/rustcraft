#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"

# ============================================================================
# One-command PS Vita build + Wi-Fi OTA Auto-Update Server
# - First run (or --vpk): builds full RustCraft.vpk (with updater.bin) + starts OTA server
# - Next runs: fast-compiles eboot.bin only (~seconds) + starts/updates OTA server
# ============================================================================

FORCE_VPK=0
DEBUG_MODE=0
FORWARD_ARGS=()

for arg in "$@"; do
    case "$arg" in
        --vpk|--full)
            FORCE_VPK=1
            ;;
        --debug)
            DEBUG_MODE=1
            ;;
        --help|-h)
            echo "Usage: ./scripts/ota_vita.sh [--vpk] [--debug] [--profiler]"
            echo "  (default)   Fast-builds eboot.bin (or full .vpk on first run) and starts OTA server"
            echo "  --vpk       Force building full installable RustCraft.vpk before starting OTA server"
            echo "  --debug     Use build_vita_debug.sh (DWARF symbols + debug eboot.bin)"
            echo "  --profiler  Enable profiler feature in Vita build"
            exit 0
            ;;
        *)
            FORWARD_ARGS+=("$arg")
            ;;
    esac
done

if [ "$DEBUG_MODE" -eq 1 ]; then
    BUILD_SCRIPT="$SCRIPT_DIR/build_vita_debug.sh"
    UPDATER_BIN="target/vita_build_debug/updater.bin"
else
    BUILD_SCRIPT="$SCRIPT_DIR/build_vita.sh"
    UPDATER_BIN="target/vita_build/updater.bin"
fi

if [ "$FORCE_VPK" -eq 1 ] || [ ! -f "$UPDATER_BIN" ]; then
    echo "==> Building full PS Vita VPK (with OTA updater.bin) + launching OTA server..."
    exec "$BUILD_SCRIPT" "${FORWARD_ARGS[@]}" --serve
else
    echo "==> Building fast PS Vita OTA patch (eboot.bin) + launching OTA server..."
    exec "$BUILD_SCRIPT" "${FORWARD_ARGS[@]}" --fast --serve
fi
