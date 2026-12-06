# LLM & Developer Maintenance Guide for RustCraft

This guide is designed for LLMs (and developers) to understand the codebase structure quickly, locate relevant modules, adhere to conventions, and safely add new features.

> **IMPORTANT FOR LLMs — BUGFIX PRIORITY & COMMIT DISCIPLINE:** Prioritize fixing reported bugs and regressions before adding unrelated features, keep platform `#[cfg]` code strictly inside `src/platform/`, and follow the git checkpoint discipline in [`AGENTS.md`](AGENTS.md) (one focused commit per change/fix, verified with `cargo check` and targeted tests).

---

## 1. Fast Directory Reference

> Note: Real implementations live in `src/features/*`, `src/app/*`, `src/core/*`, and `src/platform/*`. `src/{world,gameplay,graphics,ui,audio,net}/` are thin compatibility facades — edit the real modules, not the facades. The second dimension is called **Rether** everywhere.

| To modify / add: | Primary file/module: | Notes: |
|---|---|---|
| **New Block Type** | `src/features/blocks/`, `src/features/rendering/atlas/` | Built-in texture array IDs are `0..=221` (222 layers) and mod layers `222..=255` (34 custom layers, `TEXTURE_LAYER_COUNT = 256`). Verify layer limits with `test_vulkan_context_texture_array_creation`. |
| **Authoritative Server & SP** | `src/features/server/`, `src/app/session_bridge.rs` | Single `ServerCore` powers both dedicated servers and singleplayer (`LocalServerSession`) at 20 Hz, with `ReplicationHub`, `world_workers`, `op_auth`, spawn protection (`spawn-protection`, `spawn-protection-pvp`), and Survival/Creative/Adventure/Spectator modes. |
| **Server-Side Scripting (Lua)** | `src/features/scripting/`, `src/features/server/api/`, `gamemodes/`, `plugins/` | Zero-dependency Lua 5.4 VM, event bus, regions, teams, holograms, scriptable HUD/modals, dynamic worlds, and headless test runner (see [`SCRIPTING_GUIDE.md`](SCRIPTING_GUIDE.md)). |
| **Player Skins** | `src/features/player/skin.rs`, `src/features/player/skin_png.rs`, `src/features/server/skins.rs` | Hardened Minecraft 64×64 / 64×32 PNG importer normalized into `RCSK` v1 payloads and synced to clients (see [`SKINS_GUIDE.md`](SKINS_GUIDE.md)). |
| **OP Authentication** | `src/features/server/op_auth.rs`, `src/features/server/permissions.rs`, `src/features/net/server/client_io.rs` | Per-server `server-id` in `ops.txt` + one-time `nonce` challenge-response (`OpAuthChallenge`/`OpAuthResponse`), toggled via `op-password-required` in `server.properties`. |
| **New Mob Type** | `src/gameplay/mob.rs` | Add a `MobKind` variant (15 current kinds), define bounding boxes & AI tick, and add draw calls in the software and Vita renderers. |
| **Dynamic Weather** | `src/world/weather.rs` | Manage weather states (Clear, Rain, Thunderstorm), precipitation by biome temperature (rain/snow), storm audio, lightning flash, and `/weather` commands. |
| **Villages & Trading** | `src/world/mod.rs`, `src/gameplay/trading.rs` | Village layout generator, professions, trade offerings, emerald currency, and trading window in `src/ui/container_ui.rs`. |
| **Field Guide** | `src/gameplay/achievements.rs`, `src/gameplay/mob.rs`, `src/ui/achievements.rs`, `src/world/storage.rs` | Track milestone branches, encountered creatures, discovered blocks, localized toasts, and per-slot progress files. |
| **Recipe Book** | `src/gameplay/recipe.rs`, `src/app/containers.rs`, `src/ui/inventory_ui.rs` | At crafting tables, browse recipes unlocked by collecting every ingredient type and load available recipes into the 3x3 grid. |
| **New Texture / Atlas Layer** | `src/graphics/atlas.rs`, `src/graphics/gpu/mod.rs` | Add variant to `TextureId`, procedural rasterizer in `atlas.rs`, bidirectional layer mapping in `gpu/mod.rs`, and adjust `TEXTURE_LAYER_COUNT`. |
| **New UI Screen / Element** | `src/ui/` (`hud.rs`, `menu.rs`, `inventory_ui.rs`, `container_ui.rs`, `minimap.rs`) | Use functions in `src/ui/draw.rs` (`fill_rect_alpha`, `draw_text_shadowed`). |
| **Player / Physics / Movement** | `src/gameplay/physics.rs`, `player.rs` | Physics uses AABB sweeps. Maintain step-up, crouching checks, and fluid buoyancy. |
| **World Generation / Biomes** | `src/world/mod.rs` (in `Chunk::generate`) | 20 biomes via noise axes in `get_biome_at()`. Uses `src/core/noise.rs`. Villages, ruins, wells, underwater vegetation (kelp/seagrass). |
| **Procedural Sound / Audio** | `src/audio/synth.rs`, `src/audio/sound.rs` | Synthesize waveform in `synth.rs`, trigger via `AudioEngine::play_sound` or `play_spatial_sound`. |
| **Soundtrack / Music** | `src/audio/soundtrack.rs` | Streaming background music player (OGG/Opus) with category shuffle and UI toast notifications. |
| **Audio Platform Backend** | `src/audio/backend/` | Implement `AudioBackend` trait with ring buffer / hardware output stream. |
| **Crash Reporter & Sentry** | `src/core/crash_reporter.rs`, `src/cli.rs` | Global panic hook, dumps system state/breadcrumbs, optional Sentry upload. |
| **Multiplayer / Networking** | `src/net/` (`protocol.rs`, `server.rs`, `client.rs`, `relay.rs`) | TCP packet serialization, entity sync, mod exchange, LAN discovery, and reverse relay hosting. |
| **New Graphics Backend** | `src/graphics/traits.rs`, `src/graphics/gpu/` | Implement `RenderBackend` trait. |
| **Platform / OS Input Hook** | `src/platform/` (`android/`, `vita/`, `desktop/`, `xbox360.rs`) | Keep OS-specific code guarded by `#[cfg(target_os = ...)]` inside `src/platform/` only. |
| **OTA Auto-Updater (Vita & Android)** | `src/platform/ota/`, `src/platform/vita/updater.rs`, `vita/updater/main.c`, `android/.../RustCraftUpdater.java`, `scripts/dev_update_server.py` | Wi-Fi UDP discovery (`26657`) + HTTP (`26658`) startup binary & `mods/` hot-patcher. |

---

## 2. Common Workflows

### How to Add a New Block
1. **Define Block**: Open `src/world/block.rs` and add a new variant to `pub enum BlockId`. Built-in IDs currently occupy `0..=185`. Mod manifests use `186..=249`; do not assign custom IDs in the built-in range or above the 64 custom texture layers.
2. **Configure Properties**: In `src/world/block.rs`, update:
   - `from_u8(v: u8)` and `to_u8(self)`
   - `name(&self)`
   - `is_solid(&self)` / `is_transparent(&self)` / `is_fluid(&self)`
   - `break_time(&self)`
   - `texture_id(&self, face: Face)` -> map to a `TextureId`
3. **Texture Atlas**: If the block has a new texture, follow "How to Add a New Texture & Update Texture Array Layers" below.
4. **Crafting & Smelting**: Add recipes in `src/gameplay/recipe.rs` and smelting in `src/world/tile_entity.rs`.
5. **Creative Inventory**: If applicable, ensure the block is listed in `src/ui/inventory_ui.rs` in the appropriate category tab.

### How to Add a New Texture & Update Texture Array Layers (CRITICAL FOR GPU)
Whenever you add a new texture (for a block, item, mob, armor, or UI element):
1. **Add `TextureId` Variant**: In `src/graphics/atlas.rs`, add the variant to `pub enum TextureId`.
2. **Draw Texture**: In `src/graphics/atlas.rs` within `TextureAtlas::generate()`, add procedural rasterization for the new texture:
   ```rust
   atlas.set(TextureId::MyNewTexture, generate_my_texture());
   ```
3. **Map in GPU Texture Array** in `src/graphics/gpu/mod.rs`:
   - In `VulkanContext::layer_from_texture_id(id)`: assign the next available standard layer number `N` before `TextureId::Custom`.
   - Update `TextureId::Custom(idx)` base offset: `N + 1 + clamped`.
   - In `VulkanContext::texture_id_from_layer(layer)`: add the reverse mapping for layer `N => TextureId::MyNewTexture`, and update the `Custom` range: `l if l >= (N + 1) && l < (N + 1) + 64 => TextureId::Custom(...)`.
   - Update `pub const TEXTURE_LAYER_COUNT: u32 = (N + 1) + 64;`.
4. **WGPU Limits Note**: By default, `wgpu::Limits::default().max_texture_array_layers` is 256. RustCraft automatically requests `adapter.limits().max_texture_array_layers` during `request_device`, supporting desktop GPUs up to 2048 layers. Always verify layer counts with the headless GPU test:
   ```bash
   cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation
   ```

### How to Add a New Procedural Sound Effect
1. Open `src/audio/sound.rs` and add a variant to `pub enum SoundId`.
2. Open `src/audio/synth.rs` and implement waveform synthesis (e.g. noise bandpass, frequency envelopes, white noise bursts).
3. Trigger from gameplay/app code via `audio.play_spatial_sound(SoundId::..., pos)` for 3D attenuated audio, or `audio.play_sound(SoundId::...)` for UI/global sounds.

### How to Add a New Biome
1. Open `src/world/mod.rs` and add variant to `pub enum Biome`.
2. Map noise axes in `get_biome_at(wx, wz, seed)` (continentalness, temperature, humidity).
3. In `Chunk::generate()`, define surface/subsurface blocks, height variations, and flora/structures (`decorations.push(...)`).
4. Add display name in `World::biome_name_at()`.

### How to Add a New Mob
1. Open `src/gameplay/mob.rs`:
   - Add variant to `MobKind` (e.g. `MobKind::Villager`, `MobKind::IronGolem`, `MobKind::Spider`).
   - Define its hitbox dimensions and AI behavior in `Mob::update()`.
2. Open `src/graphics/software/mod.rs` and `src/platform/vita_gxm.rs`:
   - In `Renderer::draw_mob()`, match on the new `MobKind` and define the 3D box hierarchy (head, body, limbs) with corresponding rotations and texture IDs.
3. If new mob textures are required, follow the "How to Add a New Texture & Update Texture Array Layers" section above.

### How to Extend the Field Guide
1. Add achievement prerequisites in `src/gameplay/achievements.rs`, and keep `MobKind::ALL`/its localized creature names in sync in `src/gameplay/mob.rs` and both locale files.
2. Record discoveries from successful gameplay events and add both English and Polish strings.
3. Update the guide layout in `src/ui/achievements.rs` when changing its sections. Per-world progress is stored beside each save in an `.ach` file.

### How to Work with Crash Reporter & Sentry
1. **Breadcrumbs**: Use `crate::core::logger::record_breadcrumb(category, message)` before risky operations.
2. **Testing**: Run `cargo run --release -- --crash-test` to test panic trapping and crash dump output.
3. **Crash Reports**: When RustCraft crashes, an exhaustive dump is saved to `crash-reports/crash-YYYY-MM-DD_HH-MM-SS.txt`. Check this file first when debugging panics!
4. **Sentry Target**: Pass `--sentry-dsn <DSN>` or set `SENTRY_DSN` environment variable. Disable with `--no-sentry`.

### How to Add a New UI Component
1. Open `src/ui/hud.rs` (or create a new file in `src/ui/` and export in `src/ui/mod.rs`).
2. Implement your drawing function:
   ```rust
   pub fn draw_my_widget(buffer: &mut [u32], width: usize, height: usize, value: f32) {
       // Use crate::ui::draw helpers (fill_rect, draw_text_shadowed, etc.)
   }
   ```
3. Expose a helper on `Renderer` in `src/graphics/software/mod.rs` if needed for call-site convenience.

### How to Deploy & Iterate on PS Vita and Android via OTA Auto-Updater
RustCraft includes a startup Over-The-Air (OTA) self-patcher for **PS Vita** and **Android** so code and `mods/` changes can be deployed over Wi-Fi without repacking `.vpk`/`.apk` archives on every edit:

1. **Architecture & Files**:
   - **Shared Rust OTA protocol (`src/platform/ota/`)**: `manifest.rs` (`updater.txt` & `manifest.txt` parsers), `net.rs` (UDP discovery on `26657`, blocking-safe HTTP/1.0 streaming on `26658` with `SHA-256` verification), `zip_extract.rs` (low-RAM streaming `STORED`/`DEFLATE` extractor with `.ota_tmp` atomic writes).
   - **PS Vita (`src/platform/vita/updater.rs`, `updater_ui.rs`, `vita/updater/main.c`)**: Runs in `run_vita_app()` right after the `444 MHz` clock boost and **before** `GxmRenderer::new` (freeing temporary `VitaDisplay` CDRAM blocks on drop). Stages verified `SCE\0` FSELF to `ux0:data/rustcraft/update/eboot.bin.new`, then calls `sceAppMgrLoadExec("app0:updater.bin")` so `updater.bin` can unmount `app0:`, back up `eboot.bin` to `eboot.bin.bak`, atomically rename the new `eboot.bin`, and relaunch `psgm:play?titleid=RUSTCRAFT`.
   - **Android (`RustCraftUpdater.java`, `RustCraftNative.java`, `RustCraftActivity.java`)**: Runs on `RustCraft-Bootstrap` thread **before** `System.load()`. Downloads verified `\x7FELF` library into `getCodeCacheDir()/ota/librustcraft_<sha>.so` and marks it `setWritable(false, false)` + `setReadOnly()` (mandatory for Android 14+ / API 34 W^X Safer Dynamic Code Loading). Automatically wipes stale OTA `.so` files when `PackageInfo.lastUpdateTime` changes (`adb install -r`) and restarts the Android process if a cached JVM instance already had an older `.so` mapped.
   - **PC Update Server (`scripts/dev_update_server.py`, `scripts/serve_updates.sh`)**: Live-watches `target/vita_build*/eboot.bin`, `android/app/src/main/jniLibs/arm64-v8a/librustcraft.so`, and `mods/` on disk by `(size, mtime_ns)` — no server restart needed after recompiling.

2. **Fast Build Commands for AI Agents**:
   ```bash
   # Compile ONLY eboot.bin (skips slow 45 MB .vpk packaging):
   ./scripts/build_vita.sh --fast
   # Or debug build with DWARF symbols saved to RustCraft_debug_symbols.elf:
   ./scripts/build_vita_debug.sh --fast

   # Compile & strip ONLY librustcraft.so (skips aapt2/javac/d8/apksigner):
   ./scripts/build_android.sh --fast

   # Verify OTA protocol, SHA-256 mismatch cleanup, and ZIP extractor unit tests:
   cargo test --lib platform::ota
   ```
   > **Headless Agent Warning (`--serve` / `serve_updates.sh`):** `./scripts/serve_updates.sh`, `./scripts/ota_vita.sh`, `./scripts/ota_android.sh`, and `--serve` start a long-running HTTP/UDP server on port `26658` (unless an instance is already listening on `26658`, in which case it exits `0` immediately). In automated agent tool calls, either run `./scripts/serve_updates.sh` as a background daemon (`IsDaemon=true`) and use `--fast` synchronously for builds, or let the user keep `./scripts/serve_updates.sh` open in their terminal.

3. **When `--fast` OTA Is Sufficient vs When Full `.vpk` / `.apk` Is Required**:
   - **Use `--fast` OTA** for all changes in `src/` (Rust gameplay, engine, shaders in `vita/shaders/*.cg`, JNI implementation bodies) and `mods/*.json`.
   - **Pass `--with-soundtracks`** to `scripts/serve_updates.sh` only when files inside `soundtracks/` were modified (excluded by default to avoid transferring ~43 MB of audio).
   - **Rebuild full `.apk` (`./scripts/build_android.sh`)** whenever `android/**/*.java`, `AndroidManifest.xml`, Android `res/`, or JNI method signatures in `RustCraftNative.java` change.
   - **Rebuild full `.vpk` (`./scripts/build_vita.sh`)** whenever `vita/updater/main.c` or `vita/sce_sys/` LiveArea assets change.

---

## 3. Critical Rules & Invariants
1. **Never allocate inside the render loop**:
   - Re-use buffers (like `String` scratch buffers, triangle scratch vectors).
   - Avoid `vec![]` or `.clone()` calls inside per-frame or per-pixel functions.
2. **Chunk Coordinate Math**:
   - World coordinates `(x, y, z)` map to Chunk `(cx, cz)` via integer division `(x >> 4, z >> 4)`.
   - Local coordinates inside chunk: `(x & 15, y, z & 15)`.
   - Chunk buffer index: `((x << 10) | (y << 4) | z) as usize`.
3. **Software Renderer Threading**:
   - `Rayon` operates on horizontal strips (`TILE_HEIGHT = 32`). Each thread gets exclusive mutable access to its slice of `color_buffer` and `depth_buffer`.
4. **Color Packing**:
   - Colors in buffers are packed 32-bit ARGB/xRGB: `(r << 16) | (g << 8) | b`.
   - Use `pack_color(r, g, b)` and `unpack_color(c)` from `src/ui/draw.rs`.
5. **GPU Texture Array Consistency**:
   - Every `TextureId` must have a 1-to-1 matching index in `layer_from_texture_id` and `texture_id_from_layer`.
   - `TEXTURE_LAYER_COUNT` must equal the total number of standard texture layers + 64 custom layers.

---

## 4. Troubleshooting & Fast Diagnostic Guide for LLMs

When facing crashes or bugs, use this quick reference to solve issues without wasting tokens:

### A. WGPU Validation Error: "Dimension Z value N exceeds the limit of 256"
* **Symptom**:
  ```
  In Device::create_texture
    note: label = `RustCraft texture array`
  Dimension Z value <N> exceeds the limit of 256
  ```
* **Root Cause**: `TEXTURE_LAYER_COUNT` is greater than 256, but `wgpu` device was initialized with `required_limits: wgpu::Limits::default()` (which caps array layers at 256).
* **Fix**: In `src/graphics/gpu/mod.rs`, query `adapter.limits().max_texture_array_layers` and pass it into `required_limits.max_texture_array_layers` inside `request_device()`. Ensure an error is returned if `adapter_limits.max_texture_array_layers < TEXTURE_LAYER_COUNT`.

### B. Investigating Panics & Crashes
* When RustCraft panics, read the generated crash log in `crash-reports/`:
  ```bash
  cat $(ls -t crash-reports/crash-*.txt | head -n 1)
  ```
  This file contains the panic message, exact file and line number, thread name, active game mode, and full stacktrace.

### C. Testing Without Opening a Desktop GUI Window
* Running `cargo run` launches an interactive `minifb` window which blocks headless agents or CI environments.
* Use targeted headless unit tests to verify changes:
  ```bash
  # Test GPU texture array creation & shaders offscreen:
  cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation

  # Test all unit tests:
  cargo test

  # Compile release binary to verify optimizations and linking:
  cargo build --release
  ```

### D. Testing & Falling Back on Different Renderers
* If GPU/Vulkan fails or needs comparison against software rasterizer:
  ```bash
  cargo run --release --bin rustcraft --renderer software   # Pure multi-threaded CPU software rasterizer
  cargo run --release --bin rustcraft --renderer opengl     # Hardware OpenGL / GLES backend
  cargo run --release --bin rustcraft --renderer vulkan     # Hardware Vulkan backend (default)
  ```
* Or override WGPU backend via environment variable:
  ```bash
  WGPU_BACKEND=gl cargo run --release
  WGPU_BACKEND=vulkan cargo run --release
  ```
