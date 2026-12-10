# AGENTS.md — RustCraft Architecture & AI Rules

## 1. Mandatory Rules for AI Agents
1. **Bugfix-First Discipline:** Prioritize fixing reported bugs and regressions cleanly before adding unrelated new features, and verify every fix with targeted unit tests.
2. **Strict Platform Isolation (`#[cfg]`):** NEVER put platform `#[cfg(...)]` or `cfg!(...)` in `src/features/` or `src/core/`. All OS/console/WASM/GPU-availability branching belongs exclusively in `src/platform/`.
3. **90/10 Self-Documenting Standard:**
   - **90% Code & Types:** Use strong types (`WorldPos`, `ChunkPos`, `LocalPos`, `BlockFace`), enums, and small single-purpose files (**150–350 LOC**, hard split >400–450 LOC) with narrow `pub use` facades in `mod.rs` (`pub(super)`/private internals).
   - **10% Micro-docs:**
     - `//!` (2–3 lines) at the top of key files: responsibility, state mutated, inputs/outputs.
     - `// DLACZEGO:` only for non-obvious invariants (CCW winding, AO diagonal flip, Vita RAM/CDRAM/affinity, WGPU layer limits, WASM/WebGL constraints).
     - Update the `src/` map below whenever files move; do NOT create extra `.md` docs or "what" comments.
4. **Git Checkpoint Discipline:** Never keep more than **1 module** or **1 change/fix** uncommitted — make a `git commit` between every change. The code must compile cleanly (run `cargo check` on supported targets and relevant tests) before every `git commit`.
5. **Never Run `cargo run` in Headless Mode:** Launches an interactive `minifb` window and blocks. Use `cargo check` / `cargo test` / `cargo build`.

---

## 2. Coordinate System & Voxel Invariants
- **Coordinate System:** Right-handed OpenGL-style, column-major `Mat4` ([src/core/math.rs](src/core/math.rs)).
  - `+Y`: Up | `-Z`: North (`BlockFace::North`, initial camera `yaw = -π/2`) | `+Z`: South | `+X`: East | `-X`: West.
- **Chunk Layout:** `16 × 128 × 16` (`CHUNK_WIDTH = 16`, `CHUNK_HEIGHT = 128`, `CHUNK_DEPTH = 16`), 8 subchunks (`16` height each).
  - Flat index: `((x << 11) | (y << 4) | z)`. Negative world coords map via `wx >> 4` and `wx & 15` ([src/core/coords.rs](src/core/coords.rs)).
- **Face Winding & AO:** **CCW** when viewed from outside the cube (`(v1 - v0) × (v2 - v0)` points along outward normal), with dynamic quad diagonal flip (`ao_a + ao_c < ao_b + ao_d`) to prevent AO interpolation artifacts.
- **WGPU Texture Array Limit:** Built-in IDs `0..=250` (251 layers), mod IDs `251..=255` (5 custom layers, `TEXTURE_LAYER_COUNT = 256`). Keep `BUILTIN_TEXTURE_COUNT`, `CUSTOM_TEXTURE_LAYERS`, `layer_from_texture_id`, `texture_id_from_layer`, and `required_limits.max_texture_array_layers = adapter_limits.max_texture_array_layers` in sync. Verify with `cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation`.
- **Zero-Allocation Hot Paths:** Never allocate per-frame or per-pixel inside `software` rasterizer loops.

---

## 3. Tech Stack & Target Differences (`Cargo.toml`)
- **Shared Core:** `bytemuck`, `flate2` (rust_backend), `lewton`, `opus-pure`, `chacha20poly1305`, `hkdf`, `sha2`, `getrandom`.
- **Priority Targets (100% support & verified on every commit):**
  - **Linux (`x86_64-unknown-linux-gnu`) + `rustcraft-server`:** `minifb`, `wgpu 0.19` (Vulkan/GL), `pollster`, `rayon`, `gilrs`, `sentry`, `x11-dl`.
  - **Windows (`x86_64-pc-windows-gnu`):** same + `windows-sys` (Win32 mouse capture, WaveOut/JobObject); `wgpu` (DX12/Vulkan).
  - **Sony PS Vita (`armv7-sony-vita-newlibeabihf`):** nightly + `-Z build-std=std,panic_abort`, zero external GPU/UI crates; raw VitaSDK FFI (`libgxm` Cg→GXP via `build.rs`, `SceAudioOut`, `SceCtrl`, `ux0:`/`app0:` storage, 180 MB `_newlib_heap_size_user`, core affinity masks `0x00010000`/`0x00020000`/`0x00040000`).
- **Secondary Targets (kept clean in `src/platform/`):**
  - **Android (`aarch64-linux-android`):** `cdylib`, `jni-sys`, `rayon`, `wgpu`, `ANativeWindow` + multi-touch virtual controls.
  - **Web / WASM (`wasm32-unknown-unknown`):** `cdylib`, `wasm-bindgen`, `web-sys`, `js-sys`, HTML5 2D Canvas software backend, single-threaded.
  - **macOS (`aarch64-apple-darwin` / `x86_64-apple-darwin`):** `minifb` + `wgpu` (Metal), `rayon`, `gilrs`, `sentry`. *(Note: compiling `ring` C sources from Linux fails without a Darwin SDK; run check/build on macOS or CI `.github/workflows/build-macos.yml`.)*
  - **Xbox 360 (`powerpc-unknown-linux-gnu --features xbox360`):** Legacy code preserved in `src/platform/xbox360.rs` (unmaintained).

---

## 4. Verification Commands (`cargo check` / `cargo test`)
```bash
# Priority #1: Linux + rustcraft-server + tests
cargo check --all-targets
cargo test --lib

# Priority #1: Windows (via mingw-w64)
cargo check --target x86_64-pc-windows-gnu --all-targets

# Priority #1: PS Vita (requires VITASDK=/usr/local/vitasdk & nightly rust-src)
VITASDK=/usr/local/vitasdk RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C target-cpu=cortex-a9" \
  cargo check --target armv7-sony-vita-newlibeabihf -Z build-std=std,panic_abort --bin rustcraft

# Secondary: Android & Web/WASM
cargo check --target aarch64-linux-android --lib
cargo check --target wasm32-unknown-unknown --lib

# Secondary: macOS (run on Darwin host / CI)
cargo check --target aarch64-apple-darwin --bins --lib

# GPU texture array invariant test
cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation
cargo test --lib platform::ota
```
*(Crash dumps live in `crash-reports/crash-*.txt`; read the newest before guessing.)*
- **OTA Fast-Iteration (`PS Vita` & `Android`):** Use `./scripts/build_vita.sh --fast` (`eboot.bin` only) and `./scripts/build_android.sh --fast` (`librustcraft.so` only) to push Rust/shader/`mods/` changes to a running `./scripts/serve_updates.sh` (`UDP 26657` / `HTTP 26658`). Rebuild full `.apk`/`.vpk` only when `*.java`, `AndroidManifest.xml`, `vita/updater/main.c`, or `vita/sce_sys/` change. Note: `serve_updates.sh` / `--serve` blocks in the foreground (run as daemon if started by an agent).

---

## 5. Living `src/` Directory Map *(update after every structural commit)*
- `src/lib.rs`, `src/main.rs`, `src/cli.rs`, `src/bin/rustcraft-server.rs` — crate root, entrypoints, CLI, dedicated server/relay.
- `src/core/` — zero-platform-`#[cfg]` foundational types (`coords`, `events`, `math`, `noise`, `i18n`, `logger`, `build_info`, `controls`, `settings`, `crash_reporter`, `profiler`, `profiler_server`).
- `src/platform/` — Platform Abstraction Layer (PAL) & all OS/console/GPU/audio `#[cfg]` backends: `traits` (`capabilities()`), `threading`, `storage`, `clipboard`, `net`, `system`, `ota/` (`manifest`, `net`, `zip_extract`), `mouse_capture`, `gamepad`, `desktop/` (`window`, `gamepad`, `mouse_capture`, `discord`), `macos`, `web/` (`mod`, `input`, `gamepad`, `net`, `storage`, `webgl/` [`mod`, `passes`, `shaders`, `textures`, `chunks`, `entities`]), `android/` (`event_queue`, `gamepad`, `pointer_keyboard`, `touch`, `touch_types`, `touch_layout`, `touch_gestures`, `overlay`, `overlay_primitives`, `input_bridge`, `lifecycle`, `jni`, `ffi`), `vita/` (`gxm/` [`ffi_defs`, `programs_fx`, `chunk_pool`, `weather`, `postfx`, ...], `lifecycle`, `updater`, `updater_ui`, `display`, `input`, `ime`, `panic_log`), `wgpu/` (incl. `surface/` [`mod`, `arena`, `cull`, `shaders`, `pipelines`, `entities`, `passes`, `tests`]), `gpu_bridge`, `audio/`, `xbox360.rs` (legacy).
- `src/features/` — zero-platform-`#[cfg]` modular game domains:
  - `blocks/` — `BlockId`, physical/optical/tool/drop properties, UV/texture mappings.
  - `meshing/` — pure CPU chunk/subchunk mesh builder (face culling, AO diagonal flip, water/foliage, `shapes/iron_bars`).
  - `physics/` — AABB player/mob collision, ladder/fluid physics, DDA voxel raycasting.
  - `world/` — chunks, `dimension` (`DimensionId::Overworld`/`Rether`, `DimensionStorage`), `portals` (seamless linking/detection), `schematic` (`RCSCHEM1` binary schematics/snapshots), biomes, `gen/` (`terrain`, `trees`, `structures`, `structures_extra`, `underground`, `village`, `village_buildings`, `castle`, `castle_outer`, `castle_keep`, `castle_dungeon`, `floating_island`, `rether`, `rether_structures`, `rether_castle`, `locate`), lighting, fluids, farming, ruststone, TNT, weather, storage (`codec`, `codec_entities`, `save_meta`).
  - `entities/` — mobs (`mob/sound_cue` for replicated audio), AI/spawning/combat/breeding/villager trading; dropped items, arrows, particles.
  - `player/` — `Player`, `death_cause`, `skin` (`RustcraftSkin`, `RCSK` v1), `skin_png` (hardened Minecraft PNG importer), inventory (`ops`, `gestures`)/hotbar/armor, crafting recipes, quests, achievements.
  - `rendering/` — procedural `atlas` (incl. `atlas/rether`, `atlas/woods`), `armor_textures`, `camera`, `chest_model`, `clouds`, `font`, `gpu_batch/` (`mod`, `entities`, `models`, `weather`), `lighting`, `player_parts`, `skin_parts`, `software` rasterizer (`portal` seamless passes, `skin_raster`), `traits`, `wgpu_facade`.
  - `ui/` — `draw`, `widgets`, `hud/` (`script_hud`), `script_modal/` (`mod`, `grid_ui`, `dialog_ui`), `inventory/`, `minimap/` (incl. `tiles`), `worldmap`, `player_list_ui`, `chat/`, `skin_browser`, `loading_screen`, menus (`main_menu`, `pause`, `settings`, `saves`, `multiplayer`, `questbook`, `death`, `overlay`).
  - `audio/` — procedural `synth/` (incl. `portals`), `mixer/` (`music_bus` dual-dimension stereo LPF), `engine/`, `spatial`, `sound/` (WAV/OGG/Opus), `soundtrack/` (`playlist`, `playlist_resolve`, `dimensions` per-dimension JSON rules & portal transitions).
  - `net/` — multiplayer `protocol/`, `client/`, `server/` (incl. `properties`), `relay/`, `discovery`, `server_log`, `websocket`.
  - `scripting/` — zero-dep server-side Lua 5.4 VM (`lua/` [`lexer`, `ast`, `bytecode`, `parser`, `compiler`, `value`, `vm`, `vm_ops`, `patterns`, `stdlib`, `mod`]), `manifest`, `store`, `scheduler`, `profiler`, `luals`, `test_runner`, `host`, `bindings/` (`mod`, `events_cmd`, `ui_items`, `world_player`, `world_f4`, `entities_f4`), `tests`.
  - `server/` — authoritative `ServerCore`, `api/` (`mod`, `types`, `events`, `event_bus`, `regions`, `teams`, `item_meta`, `ui_state`, `holograms`, `commands_script`, `tests`), `worlds` (`WorldRegistry`, `WorldRules`, `DynamicWorld`), `bans` (`BanStore`), `op_auth` (per-server SHA-256 OP key derivation & challenge-response proofs), `command_help`, `commands_locate`, `commands_mod`, `commands_tpa`, `worldmap_stream`, `p3_tests`, `p4_tests`, `replication` (`ReplicationHub`, `PlayerDirty`, `WorldDirty`, `Replicated`), `movement_auth` (`movement_auth_tests`), `packet_dispatch`, `world_store`, `world_workers`, `persistence` (`persistence_containers`), `chunk_stream`, `portals`, `portal_build`, `player_state`, `skins`, `block_drops`, `inventory_auth`, `inventory_containers`, `inventory_use`, `inventory_actions`, `entities` (`entities_tick`, `entities_audio`, `entities_arrows`), `simulation` (`sim_blocks`, `sim_blocks_tests`, `sim_fluids`, `sim_leaves`, `sim_interact`, `sim_pressure_plates`), `quest_actions`, `local_session` (`local_session_save`), permissions (`PermissionLevel 0..4`, `OpsStore`), unified commands.
  - `modding/` — custom blocks/items/recipes/commands, JSON parser, procedural mod texture synthesis.
  - `autotest/` — automated gameplay smoke-test runner & HUD overlay (`runner`, `stages_gameplay`, `overlay`).
- `src/app/` — top-level game loop & state machine (`init`, `frame`, `discord`, `gamepad_ui`, `progress`, `session_bridge` [`session_bridge_tests`], `types`, `helpers`, `profiler`, `gameplay/`, `containers/` [incl. `gestures`], `multiplayer/`, `menus/` [incl. `script_modal`]).
- `src/{world,gameplay,graphics,ui,audio,net,engine}/` — thin `pub use` compatibility facades delegating to `src/features/` & `src/platform/`.
