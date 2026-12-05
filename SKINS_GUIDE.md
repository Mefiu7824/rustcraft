# RustCraft Player Skins Guide (`SKINS_GUIDE.md`)

RustCraft supports custom **Minecraft-compatible PNG skins** (`64×64` modern format and legacy `64×32` format) with full inner + outer overlay layers (hat, jacket, sleeves, pants) and both **Classic** (4 px arms) and **Slim** (3 px arms) models.

---

## 1. Quick Start (Installing Your Skin)

1. Obtain a standard Minecraft PNG skin (`64×64` or `64×32`, `<= 64 KiB`).
2. Create a `skins/` folder next to your RustCraft executable (or in the working directory):
   - **Desktop (Linux / Windows / macOS):** `./skins/player.png` (or `<exe_dir>/skins/player.png`)
   - **Android:** `<app_files>/skins/player.png`
   - **PS Vita:** `ux0:data/rustcraft/skins/player.png`
3. Launch RustCraft. Your skin is automatically validated on startup, rendered in third-person (`F5`), and uploaded once to multiplayer servers when you join.
4. If the file is missing, oversized, corrupted, or has unsupported dimensions, RustCraft logs a warning and falls back to the built-in default player skin.

> **Security note on skin paths:** Local skin selection is strictly restricted to a single filename inside `skins/` (default `player.png`). Path separators (`/`, `\`), `..`, drive prefixes (`:`), and hidden dotfiles are rejected before touching the filesystem, and file size is verified (`<= 64 KiB`) before reading.

---

## 2. Supported Formats & Automatic Conversion

| Input PNG | Handling |
|---|---|
| `64×64` PNG (8-bit Grayscale, RGB, Indexed `PLTE`+`tRNS`, Grayscale+Alpha, RGBA) | Validated, decoded into 64×64 RGBA8, base-layer pixels normalized to opaque (`alpha = 255`), second-layer overlays preserve alpha cutout (`alpha >= 128`). |
| `64×32` legacy Minecraft PNG | Automatically upgraded to `64×64` (standard Minecraft 1.8+ layout: right arm/leg copied to left arm/leg slots; outer body overlays initialized transparent while preserving the `32..64 × 0..16` hat layer). |
| Non-PNG, interlaced (`Adam7`), 16-bit, APNG/animated, wrong resolution, or `> 64 KiB` | Rejected cleanly with a descriptive error. |

### Model Variants
- **Classic (`variant = 0`):** 4-pixel-wide arms (Steve layout).
- **Slim (`variant = 1`):** 3-pixel-wide arms (Alex layout).

---

## 3. RustCraft Native Skin Format (`RCSK` v1)

Clients upload raw PNG bytes (`ClientPacket::PlayerSkin`, opcode `0x24`), but **servers never forward raw client PNG bytes to other players**. Instead, the server decodes, validates, normalizes, and re-encodes every accepted skin into RustCraft's compact binary format (`RCSK` v1) before broadcasting (`ServerPacket::PlayerSkinSync`, opcode `0xAD`):

```text
Offset  Size  Field
------  ----  -----------------------------------------------------------
0       4     Magic bytes: "RCSK" (0x52 0x43 0x53 0x4B)
4       1     Version: 1
5       1     Model variant: 0 = Classic (4 px arms), 1 = Slim (3 px arms)
6       2     Reserved flags (0x00, 0x00)
8       N     Zlib-compressed raw 64×64×4 RGBA8 pixels (exact 16,384 bytes decompressed)
```

An empty payload (`0` bytes) in `ServerPacket::PlayerSkinSync` instructs clients to clear a player's custom skin and revert to the default skin.

---

## 4. Multiplayer Security & Hardening Model

Every skin upload is treated as untrusted input:

- **Pre-allocation size cap (`64 KiB`):** Wire decoders check the declared byte length (`<= 65,536`) *before* allocating a buffer, preventing OOM from spoofed packet lengths.
- **Zero-`unsafe` hardened PNG decoder:** Verifies PNG magic, `IHDR` dimensions (`64×64` or `64×32`) before reading `IDAT`, validates CRC32 on all critical chunks (`IHDR`, `PLTE`, `IDAT`, `IEND`), strips all ancillary/metadata/APNG chunks (`tEXt`, `zTXt`, `iTXt`, `acTL`, `fcTL`, `fdAT`, etc.), and rejects trailing bytes after `IEND`.
- **Decompression bomb defense:** Zlib decompression is hard-capped at `expected_raw_bytes + 1` via `.take(...)` for both PNG `IDAT` streams and `RCSK` wire payloads.
- **Server-side normalization & re-encoding:** Other clients only ever receive server-generated `RCSK` v1 bytes, eliminating PNG parser/polyglot/metadata exploits across clients.
- **Auth-bound player slot:** The server always binds uploaded skins to the authenticated sender's `player_id` (clients cannot overwrite another player's skin).
- **Rate limiting & deduplicated cache:** Uploads are rate-limited (1 per 5 seconds per player), cached in a bounded in-memory map (`<= 128` entries) with SHA-256 content-hash deduplication, synchronized to late joiners on login, and evicted automatically on disconnect.

---

## 5. Platform & Renderer Support

| Platform / Renderer | Local & Remote Custom Skins |
|---|---|
| **Desktop Software Renderer** | Full support (`64×64` inner + outer overlays, Classic & Slim arms). |
| **Desktop WGPU (Vulkan / DX12 / OpenGL / Metal)** | Full support via the zero-allocation overlay rasterizer pass. |
| **Web / WASM (WebGL2)** | Falls back to default player skin (browser builds do not load local filesystem `skins/` and direct WebGL2 uses atlas player meshes). |
| **PS Vita (Hardware GXM)** | Falls back to default player skin to stay within Vita CDRAM/VRAM atlas constraints. |
| **Android** | Local `skins/player.png` supported under `<app_files>/skins/` when using the software/WGPU overlay path. |

---

## 6. Troubleshooting

- **My skin does not appear:** Check the log for `[SKIN]` lines. Ensure the file is named `player.png` inside `skins/`, is a valid non-interlaced `64×64` or `64×32` PNG, and is `<= 64 KiB` (re-save with PNG compression / strip metadata if slightly over 64 KiB).
- **My skin did not update immediately in multiplayer:** The server enforces a 5-second cooldown between skin uploads per player.
- **Other players still see the default skin:** Check that the server is running a RustCraft build supporting `PlayerSkin` (`0x24`) / `PlayerSkinSync` (`0xAD`) and check server logs for `[SKIN]` rejection reasons.
