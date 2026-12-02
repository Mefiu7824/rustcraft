#!/usr/bin/env bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"

# Automatically add ~/.cargo/bin to PATH if present
export PATH="$HOME/.cargo/bin:$PATH"

# Terminal color codes
GREEN='\033[0;32m'
BLUE='\033[0;34m'
YELLOW='\033[1;33m'
RED='\033[0;31m'
NC='\033[0m'

echo -e "${BLUE}=== Building RustCraft for WebAssembly (WASM) ===${NC}"

# Check if wasm32 target is installed
if command -v rustup &> /dev/null; then
    if ! rustup target list --installed | grep -q "^wasm32-unknown-unknown$"; then
        echo -e "${YELLOW}Installing wasm32-unknown-unknown target via rustup...${NC}"
        rustup target add wasm32-unknown-unknown
    fi
elif ! rustc --print target-list | grep -q "wasm32-unknown-unknown"; then
    echo -e "${RED}Error: wasm32-unknown-unknown target not supported in compiler.${NC}"
    exit 1
fi

# Check for wasm-pack or wasm-bindgen
if command -v wasm-pack &> /dev/null; then
    echo -e "${GREEN}Using wasm-pack...${NC}"
    wasm-pack build --target web --out-dir web/pkg --release
elif command -v wasm-bindgen &> /dev/null; then
    echo -e "${GREEN}Compiling via cargo + wasm-bindgen-cli...${NC}"
    cargo build --target wasm32-unknown-unknown --release --lib
    wasm-bindgen target/wasm32-unknown-unknown/release/rustcraft.wasm --out-dir web/pkg --target web --no-typescript
else
    echo -e "${YELLOW}Neither wasm-pack nor wasm-bindgen found.${NC}"
    echo -e "You can install required tools via:"
    echo -e "  cargo install wasm-pack"
    echo -e "  or"
    echo -e "  cargo install wasm-bindgen-cli"
    exit 1
fi

echo -e "${GREEN}✓ WebAssembly package built successfully in web/pkg!${NC}"

if [[ -d "soundtracks" ]] && command -v python3 &> /dev/null; then
    echo -e "${BLUE}Staging streaming soundtracks into web/soundtracks/...${NC}"
    rm -rf web/soundtracks
    mkdir -p web/soundtracks
    cp -r soundtracks/. web/soundtracks/
    python3 - <<'PY'
import json
from pathlib import Path

root = Path("soundtracks")
manifest_path = root / "manifest.json"
min_delay, max_delay = 12.0, 35.0
manifest_map = {}
if manifest_path.is_file():
    data = json.loads(manifest_path.read_text(encoding="utf-8"))
    settings = data.get("settings") or {}
    min_delay = float(settings.get("min_delay_seconds", min_delay))
    max_delay = float(settings.get("max_delay_seconds", max_delay))
    for item in data.get("tracks") or []:
        f = item.get("file")
        if f:
            manifest_map[f.replace("\\", "/")] = item

def prettify(stem: str) -> str:
    return " ".join(w.capitalize() for w in stem.replace("_", " ").replace("-", " ").split())

tracks = []
for path in sorted(root.rglob("*")):
    if path.is_file() and path.suffix.lower() in {".opus", ".ogg", ".wav"}:
        rel = path.relative_to(root).as_posix()
        meta = manifest_map.get(rel, {})
        parent_cat = path.parent.name.lower() if path.parent != root else "uncategorized"
        if parent_cat not in {"creative", "survival", "menu", "uncategorized"}:
            parent_cat = "uncategorized"
        cats = meta.get("categories") or ([meta["category"]] if "category" in meta else [parent_cat])
        tracks.append({
            "id": meta.get("id") or path.stem,
            "title": meta.get("name") or meta.get("title") or prettify(path.stem),
            "artist": meta.get("artist") or "RustCraft",
            "file": rel,
            "categories": [str(c).lower() for c in cats],
        })

out = {
    "min_delay_seconds": min_delay,
    "max_delay_seconds": max(min_delay, max_delay),
    "tracks": tracks,
}
Path("web/soundtracks/web_index.json").write_text(json.dumps(out, ensure_ascii=False, indent=2), encoding="utf-8")
print(f"Indexed {len(tracks)} web soundtrack tracks")
PY
fi

if [[ "${1:-}" == "--serve" ]]; then
    PORT="${2:-8080}"
    echo -e "${BLUE}Serving RustCraft Web at http://127.0.0.1:${PORT} ...${NC}"
    exec python3 -m http.server "$PORT" --directory web
else
    echo -e "${BLUE}To run the game in your browser, launch a local HTTP server in the web/ directory:${NC}"
    echo -e "  cd web && python3 -m http.server 8080"
    echo -e "  or run: ./scripts/build_web.sh --serve"
    echo -e "And then open in your browser: http://localhost:8080"
fi
