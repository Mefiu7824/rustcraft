# RustCraft Roadmap — Instructions for LLM Agents

This file is the single source of truth for pending bugfixes and features in this repository. Several different LLM agents may work on it at different times and in any order. Read **"Rules for agents"** fully before touching code, then pick tasks.

---

## 0. Read first (project context)

Before your first task, skim these files in the repo root (only the parts relevant to your task): `AGENTS.md` (architecture rules), `ARCHITECTURE.md`, `LLM_GUIDE.md`.

Corrections to `LLM_GUIDE.md` (parts of it are outdated):
- Real code lives in `src/features/*` (platform-agnostic gameplay), `src/app/*` (game loop, menus, containers, multiplayer glue), `src/core/*` (settings, i18n, crash reporter, profiler), `src/platform/*` (all `#[cfg]` OS/GPU code). `src/{world,gameplay,graphics,ui,audio,net}/` are thin compatibility facades — edit the real modules, not the facades.
- Built-in block/item IDs are `0..=192`, mod IDs start at `193`. The WGPU texture array is already at **256 layers** (229 built-in + 27 custom), so do **not** casually add new texture layers; reuse existing textures or verify the layer limit first (see "How to Add a New Texture" in `LLM_GUIDE.md`).
- The second dimension is called **Rether** (not "Nether") everywhere in code, UI and locales. Use that name.
- **Commit policy in this file overrides** the "commit between every change" line in `LLM_GUIDE.md` (see rule 3 below and task `H-01`).

Platform facts that matter for most tasks:
- Renderers: multithreaded **CPU software rasterizer** (Rayon), **WGPU** hardware renderer (`src/platform/wgpu/`, shaders in `src/platform/wgpu/shaders.rs`), and a bare-metal **PS Vita GXM** renderer (`src/platform/vita/gxm/`). Any rendering change must work in **software and WGPU**; Vita GXM parity is best-effort (see rule 5).
- Platforms: desktop (Linux/Windows/macOS/FreeBSD), Android (`src/platform/android/`, `android/`), Web/WASM (`src/platform/web.rs`, `web/`, single-threaded software renderer), Vita, Xbox 360 (**unmaintained — ignore**).
- UI text goes through `locales/en.json` and `locales/pl.json` (`src/core/i18n.rs`).
- Server: headless binary `src/bin/rustcraft-server.rs`, networking in `src/features/net/`, config file `server.properties` in the repo root (also packaged by `scripts/build_server.sh`).

---

## 1. Rules for agents

### 1.1 Picking work
- Tasks are ordered by priority: **P0 (critical) → P1 → P2 → P3 → P4**. Take the highest-priority unchecked task you can complete in this session. Do not start feature work (P3/P4) while P0/P1 bugs remain unchecked, unless the user explicitly says so.
- Tasks are independent unless a task says `Depends on:`. If a dependency is unchecked, do it first or pick another task.
- Do not start a task marked `[x]`. A task marked `[~]` is partially done: read its note and continue.
- Stay inside the task's scope. No drive-by refactors.

### 1.2 Checkbox protocol
- `[ ]` not started · `[~]` partially done (add a one-line note saying what remains) · `[x]` done and verified.
- Tick the box **in the same commit as the code change**. Never make a commit that only ticks a box.
- Tick `[x]` only when the **Acceptance criteria** are met and the checks in 1.4 pass for every target you touched. If something could not be verified (e.g. on a real Android device), tick `[~]` and state exactly what is unverified.
- Notes: max 2 lines per task. No logs or diffs in this file.

### 1.3 Commit policy (important — avoid wasting tokens)
- **One commit per completed task.** For tasks marked `LARGE` (they list milestones `M1, M2, …`) make **one commit per milestone** — not per file, not per small edit.
- **Never** commit: work in progress, formatting-only changes, a single file of a multi-file change, a checkbox tick on its own, or a "fix typo in previous commit". Fix such things *before* committing.
- Do not amend, squash, rebase, force-push, or create branches unless the user asks.
- Commit message: one line, `type(ID): summary` — e.g. `fix(P0-03): drop chest contents when chest is broken`. Optional body: max 2 short lines.
- Run only what is needed before a commit (1.4). Do not run the whole test suite after every edit.
- Use quiet commands: `git status --short`, `git diff --stat`, `git commit -q`. Never print full diffs or long logs into the conversation.
- If you have uncommitted work from an earlier finished task, commit it first so every commit maps to exactly one task.
- If a task is impossible or blocked, revert your changes, mark it `[~]` with the blocker (one small commit is allowed for that), and move on. Never commit half-working code.

### 1.4 Verification (cheapest check that is sufficient)
- Always: `cargo check` (desktop) and the relevant unit tests (`cargo test --lib <module>`; the project has ~277 unit tests — run all of them only before ticking a `LARGE` milestone or when you changed shared code).
- Touched `src/features/net/`, `src/bin/rustcraft-server.rs`, or `server.properties`: also `cargo check --bin rustcraft-server`.
- Touched anything that could affect the web build: `cargo check --target wasm32-unknown-unknown` (or `./scripts/build_web.sh` if the toolchain is installed).
- Touched Android code: `./scripts/build_android.sh --fast` (Rust `.so` only) — or `cargo check --target aarch64-linux-android` if the NDK is unavailable. A full `./scripts/build_android.sh` is needed only when `android/**/*.java`, `AndroidManifest.xml`, `res/` or JNI signatures changed.
- Touched user-visible strings: update **both** `locales/en.json` and `locales/pl.json`, then run `python3 scripts/sync_locales.py --check`.
- **Do not run interactive GUI builds in agent tool calls** (`cargo run` opens a `minifb` window and blocks). Use unit tests, headless tests, `--autotest`, or `rustcraft-server --server` in the background. Do not start `serve_updates.sh`/`--serve` in the foreground (see `LLM_GUIDE.md`).
- Compare `--renderer software` and `--renderer vulkan` (WGPU) behavior when a task touches rendering.

### 1.5 Platform and renderer parity
- Keep `#[cfg]` platform code inside `src/platform/` only (project rule).
- Rendering/UI features must be implemented for the **software rasterizer and WGPU**. For the Vita GXM renderer implement a matching version if it is straightforward; otherwise leave it compiling (no `todo!()` panics) and add one line to "Agent notes" ("GXM parity missing for X"). The Vita SDK is usually not installed, so do not try to build for Vita.
- Gameplay logic is **server-authoritative** in multiplayer (`src/features/net/`); clients may predict but must reconcile. Features must work in singleplayer, on the dedicated server, and when a player **hosts a session** (relay/LAN).
- New persistent data must be versioned and must not break existing worlds/settings (migrate or default).
- Protocol changes: keep client and server in sync; bump the protocol version if one exists.
- Do not add heavy dependencies without need; they must build for desktop, Android, and WASM if the code is shared.
- Never allocate in per-frame/per-pixel code paths (project rule from `LLM_GUIDE.md`).

### 1.6 Token-saving habits
- On first contact, write a compact map of what you learned (file paths for the areas you touched) into **"Agent notes"** at the bottom (max ~15 lines total, shared across agents; commit it together with your task). Later agents must read those notes first instead of re-exploring.
- `rg` before opening files; read only relevant ranges; do not re-read a file after editing it.
- Do not narrate every step. Final report: what changed, what was verified, what remains.

### 1.7 Multiple agents
- Work is assumed sequential. Before editing this file, make sure you have the latest version (`git pull --rebase` if a remote exists). On conflicts in this file keep both sides' ticks.

---

## 2. Housekeeping

- [x] **H-01 — Align `LLM_GUIDE.md` with this roadmap** (do it inside the commit of your first real task, not as a separate commit)
  - In `LLM_GUIDE.md`, replace the sentence that says to create a `git commit` between every change with a pointer: "follow the commit policy in `ROADMAP.md` §1.3 (one commit per task/milestone)". Keep the P0→P3 bugfix-priority sentence, extended to P0→P4. Optionally fix the outdated paths/ID ranges listed in §0 of this file.

---

## 3. P0 — Critical (unusable builds, data loss)

- [~] **P0-01 — Android: app is permanently "not responding" and extremely laggy** `LARGE`
  - *Status:* M1–M4 implemented (dedicated native thread + event queue, WGPU default with GLES/SW fallback, mobile thread/upload caps); needs real Android device test and `cargo check --target aarch64-linux-android`.
  - Symptom: on Android the app hangs (ANR) with huge lag; GPU rendering seems not to work. Relevant code: `src/platform/android/`, `android/` (Java: `RustCraftActivity`, `RustCraftNative`, `RustCraftUpdater` OTA bootstrap), `src/platform/wgpu/`, README says Android uses an `ANativeWindow` surface with **Software / Rayon / WGPU** — find out which one is actually the default there. A multithreaded CPU rasterizer on a phone would explain the lag.
  - **M1 — Diagnose.** Determine the renderer/backend actually used on Android and log it once at startup (adapter name, backend, or "software"). Find what blocks the Android main/UI thread (game loop on the UI thread? asset/world loading? OTA bootstrap? audio init?). Write findings (2–3 lines) in "Agent notes".
  - **M2 — Threading and lifecycle.** The game loop and rendering run on a dedicated native thread, never the Android UI thread. Handle surface created/destroyed/resized and pause/resume correctly (stop rendering while paused, recreate GPU surface/resources on resume). Input events are handled promptly.
  - **M3 — Hardware GPU path.** Make the WGPU renderer work on the `ANativeWindow` surface (Vulkan, with GLES fallback) and make it the default on Android; keep software as an explicit fallback. Request only limits/features that mobile GPUs support (watch `max_texture_array_layers` — the game needs 256 layers; fail gracefully with a clear message if unsupported).
  - **M4 — Mobile budgets.** Safe mobile defaults (render distance, resolution scale, thread counts, mesh-upload budget per frame, chunk generation budget), no per-frame allocations, texture/memory limits. Keep the OTA `.so` loading behavior intact (W^X rules in `LLM_GUIDE.md`).
  - Acceptance criteria: no ANR during 10 minutes of play; stable ≥30 FPS on a mid-range phone (cannot be verified by an agent without a device → tick `[~]` and say "needs device test" unless logs/tests prove it); startup log states the hardware backend; surviving background→foreground; desktop and WASM not regressed.

- [~] **P0-02 — Audit and (if needed) redesign world saving**
  - *Status:* Implemented `RUSTCRAFT11` + `PLX1`/`ENT1` entity & extended player codec, atomic temp-file+rename writes, per-chunk corruption fallback, and round-trip tests; needs `cargo test --lib` (no `rustc` in sandbox).
  - Observation: saved worlds look suspiciously small. Note: Minecraft also saves only generated/modified chunks, compressed, so small size alone is not a bug — verify what is actually stored. Relevant: `src/features/world/storage.rs`, `tile_entity.rs`, `src/features/entities/`, `src/features/player/`, per-world `.ach` progress file.
  - The save must contain, for **both dimensions (Overworld and Rether)**: all generated and modified chunks (block IDs, per-block data/states such as farmland wetness, door open/closed, redstone-like `RustStone` state, crop growth once P1-05 exists), **tile entities** (chest and furnace inventories, smelting progress), mobs, dropped item entities, arrows, world meta (seed, time of day, weather state, spawn), player data (position, dimension, inventory, offhand, armor, health, hunger, XP if present, spawn/bed, status effects), quest/achievement/field-guide progress, villages/villager trade state, and mod data if mods add any.
  - Write an automated **round-trip unit test**: build a small world with modified blocks, a chest and furnace with items, mobs, dropped items, a player in the Rether dimension; save; load; compare. Fix every field that does not survive.
  - If the format cannot hold this, redesign: versioned format, chunk/region-based storage, compression, **atomic writes** (temp file + rename), per-chunk corruption tolerance, migration of existing saves. Check the web (WASM) and Android storage backends in `src/platform/storage.rs` still work.
  - Acceptance criteria: round-trip test passes; old worlds still load or are migrated; a crash mid-save cannot destroy the previous save.

- [~] **P0-03 — Breaking a chest must drop its contents**
  - *Status:* Implemented server-authoritative chest & furnace drops on player break and explosions, safe GUI close on container break, and 3 unit tests; needs `cargo test --lib` (no `rustc` in sandbox).
  - Code: `src/features/world/tile_entity.rs` (27-slot chest, furnace), block-break handling in `src/app/gameplay/`, server-side handling in `src/features/net/server.rs`. Breaking a chest (by player, TNT/Reaper explosion, or anything else) spawns all stored items as item entities and deletes the container. Do the same for the **furnace** (input, fuel, output).
  - Multiplayer: server-authoritative; players with the container open get the GUI closed safely; no duplication or loss.
  - Acceptance criteria: unit test for break→drops; works in singleplayer, hosted session and dedicated server.

---

## 4. P1 — High (gameplay-breaking or very visible bugs)

- [~] **P1-01 — Multiplayer: pause menu must not pause the game**
  - *Status:* Implemented live network/world ticking and keepalives across pause/settings/quest/trade/map menus + live menu backdrop; needs `cargo check` and multiplayer smoke test (no `rustc` in sandbox).
  - When connected to a server **or hosting a session** (Host Session / Stop Hosting exist in the pause menu), opening the pause menu only shows the overlay: world, simulation, and networking keep running. Singleplayer without guests may keep true pausing. Code: `src/app/menus/`, `src/app/multiplayer/`, `src/app/frame.rs`.
  - Acceptance criteria: no timeout/desync after 60+ s in the pause menu on a server; the world keeps ticking.

- [~] **P1-02 — Creative flight in multiplayer rubber-bands when flying into a block**
  - *Status:* Implemented shared AABB creative-flight collision sliding (`move_flying_player_with_collision`), server silent slide clamping, and unit tests; needs `cargo test --lib` (no `rustc` in sandbox).
  - Flying into a solid block on a server snaps the player back; expected: just blocked/sliding, like Minecraft. Likely cause: client and server use different collision/movement code or the server's movement validation teleports on rejection. Code: `src/features/physics/`, `src/features/net/`. Use the same collision code on both sides and make validation clamp instead of teleport for legitimate moves (keep rejecting clearly illegal ones).
  - Acceptance criteria: no snap-back flying into walls/floors/ceilings in creative on a server; also check `G` flight toggle in survival rules unchanged.

- [~] **P1-03 — Chest top face renders wrongly (moves with the screen, darker than the rest)**
  - *Status:* Fixed WGPU 1-frame readback camera sync (`active_overlay_camera_and_vp`), WGPU `clip.w` depth output, and sampled block/sky lights on chest lids across software/WGPU/WebGL/GXM; needs `cargo check` and visual comparison.
  - Code: `src/features/rendering/chest_model.rs` (hinged 3D chest: body, rotating lid, iron latch) used by software, WGPU and Vita GXM renderers. The lid appears to use the wrong transform (camera/screen space) and wrong lighting (darker). First find which renderer shows the bug (compare `--renderer software` and `--renderer vulkan`), then fix the transform and light sampling so the lid is in world space with the block's light, in every renderer.
  - Acceptance criteria: lid stays fixed in the world when the camera moves; brightness matches the body in light and dark spots; opening/closing animation still works.

- [~] **P1-04 — Dropping items by clicking outside the UI (Minecraft behavior)**
  - *Status:* Implemented LMB (full stack) & RMB (1 item) cursor drop outside panel bounds in inventory/crafting/chest/furnace/villager UIs with server-authoritative sync + unit tests; needs `cargo test --lib`.
  - With an item held on the cursor, clicking **outside** the inventory/container window: **left click drops the whole stack, right click drops exactly one item**. Items spawn as dropped-item entities (the `Q` drop already exists — reuse its spawn/throw logic and pickup delay). Code: `src/app/containers/`, `src/features/ui/` inventory screens, `src/features/entities/`.
  - Server-authoritative in multiplayer (validate counts, no duplication). Works in inventory, chest, furnace, crafting table, villager trading UI. Touch (Android) and gamepad/Vita: provide an equivalent only if simple; otherwise leave unchanged.
  - Acceptance criteria: behavior as above on desktop; no item loss/duplication.

- [~] **P1-05 — Crops and saplings do not behave like Minecraft**
  - *Status:* Implemented 0..=7 crop stages in `Chunk::fluid_meta` (persisted/synced, zero new texture layers), scaled crop meshing, wet/dry growth & BoneMeal, immature/mature harvest + leaf sapling drop tables, and 4 unit tests; needs `cargo test --lib`.
  - Problem: planted seedlings/crops can be harvested immediately and always drop exactly 1 item. Blocks involved (see README): `WheatSeeds`, `WheatCrop`, `CarrotCrop`, `PotatoCrop`, `Carrot`, `Potato`, `Wheat`, `Farmland`, `FarmlandWet`, `BoneMeal`, `Sapling`. First check what exists (growth stages? random ticks?), then implement:
    - Crops grow through stages on random ticks (needs light and farmland; wet farmland grows faster; `BoneMeal` advances growth). Visible stages. Prefer storing the stage as per-block data; **avoid adding many new block IDs/texture layers** (texture array is at 256 layers) — reuse textures or tint/scale if needed.
    - Harvest: immature = only the seed (1 item); mature = crop + 0–3 extra seeds (carrots/potatoes: 1–4 items, rare poisonous-potato-style extras not required).
    - Saplings: grow into a tree on random ticks when there is space and light; leaves drop saplings with low probability.
  - Growth state must be saved (P0-02) and synced in multiplayer.
  - Acceptance criteria: plant→instant break gives only seed; mature crop gives full harvest; persists across save/load; unit tests for drop tables and growth.

- [~] **P1-06 — Rether portal: player velocity is zeroed after teleport**
  - *Status:* Implemented `PortalLink::transform_velocity`/`yaw_delta_from`, server portal movement budget replenish, and momentum-preserving portal teleport confirmation; needs `cargo check` and runtime test.
  - Code: `src/features/world/portals.rs`, `dimension.rs`, player teleport logic in `src/app/gameplay/`. Preserve velocity (transformed for the destination orientation) when changing dimension. Acceptance criteria: momentum kept in singleplayer, hosted session and dedicated server.

- [~] **P1-07 — Rether portal: mobs are not visible through an open portal**
  - *Status:* Implemented server portal-observer mob ticking (`entities_tick.rs`), client `portal_mob_manager` sync/swap, and stencil/masked portal mob rendering in software, WGPU, and WebGL2 + unit tests (GXM parity missing); needs `cargo test --lib`.
  - The game renders the other dimension "seamlessly" through portals (WGPU stencil pass, software `src/features/rendering/software/portal.rs`). Entities of the other dimension are apparently not drawn in that pass, and/or the server does not send/update them until the player arrives. Fix both the rendering (entities in the portal pass, in software and WGPU) and, for multiplayer, the entity/chunk streaming for the destination region visible through the portal.
  - Acceptance criteria: a mob standing near the destination portal is visible through the portal before entering, without a large FPS drop.

- [~] **P1-08 — Rain sound keeps playing underground and indoors**
  - *Status:* Implemented full-column roof sky-exposure check, ~0.8s smooth rain gain/low-pass fade on active mixer voices (`SetAmbientRainGain`), thunder muffling, and mixer unit test; needs `cargo test --lib`.
  - Code: `src/features/world/weather.rs` (procedural rain/thunder audio), `src/features/audio/` (spatial attenuation/occlusion), `src/features/physics/` (acoustics). Rain volume must fade out within ~0.5–1 s when the player has no sky exposure (caves, buildings, under roofs) — use sky-light/heightmap above the player, not Y level, and smooth the transition. Also applies to thunder muffling if cheap.
  - Acceptance criteria: entering a cave/building mutes rain within about a second, leaving restores it, no pops.

---

## 5. P2 — Medium (UI/UX polish, defaults, platform behavior)

- [~] **P2-01 — Graphics settings: long option texts overlap the arrow buttons**
  - *Status:* Widened settings option grids (`src/features/ui/settings_ui.rs`), reserved dedicated non-overlapping arrow/label boxes (`option_arrow_and_text_rects`), added 1/2-line wrap + scale fallback (`fit_label_in_rect`/`draw_fitted_label`), fixed doubled-placeholder format calls, and added `en`/`pl` layout tests across `320×240`..`1280×720`; needs `cargo test --lib`.
  - Do **not** shorten texts. Fix the UI layout in the settings menu code (`src/app/menus/`, widgets in `src/features/ui/`): widen/auto-size boxes, reserve space for arrows, allow wrapping or two-line rows, scale text as a last resort. Test with the longest strings in `en` and `pl`, all GUI scales, and small screens (Android, Vita 960×544).
  - Acceptance criteria: no text overlaps arrows or leaves its box in either language at any GUI scale.

- [~] **P2-02 — Default volume is 20% too loud**
  - *Status:* Lowered `GameSettings::default().master_volume` (and missing-byte load fallback) from `0.5` → `0.4` (50% → 40%, exact `0.8×` across all audio categories; existing saved settings untouched) + round-trip unit test in `src/core/settings/tests.rs`; needs `cargo test --lib`.
  - Lower the **default** volume by 20% (new default = old × 0.8; record old→new values in the commit message). Settings live in `src/core/settings/`. Only the default changes — saved user settings stay as they are.
  - Acceptance criteria: a fresh settings file starts 20% quieter; existing settings untouched.

- [~] **P2-03 — Fire overlay when the player is burning**
  - *Status:* Replicated `fire_timer: f32` in `ServerPacket::PlayerVitalsSync` (`net/protocol/`, `net/client/`, `server/{replication,player_state}.rs`, `app/gameplay/{net_sync,net_sync_events,vitals}.rs`), added water/Creative/respawn extinguish + unit test (`player_state_tests.rs`), and upgraded the animated dual-sheet fire overlay (`features/ui/hud/overlays.rs`, `app/gameplay/render_scene.rs`); needs `cargo test --lib`.
  - Render a first-person screen-space flame overlay (like Minecraft) while the player is on fire (lava, burning mobs/sunlight effects, flint and steel, etc. — find the existing "burning" state; if there is none, add it with extinguishing in water and a timeout). HUD code in `src/features/ui/`; implement in software and WGPU renderers. Hidden when the HUD is off (`F1`) only if consistent with other overlays.
  - Acceptance criteria: overlay appears and disappears in sync with the burning state, also for the local player on a server.

- [~] **P2-04 — Render distance above 32 has no visible effect**
  - *Status:* Removed hardcoded `16`/`32` view-distance clamps across `app/{session_bridge,gameplay/net_sync,multiplayer/menu,menus/settings}.rs`, `features/world/streaming.rs`, `features/net/{client/state,server/config}.rs`, and `features/server/{local_session,packet_dispatch}.rs`, updated `LocalServerSession::send_view_distance` to expand `core.config.view_distance`, scaled `chunk_stream.rs` local throughput + bounded in-flight generation, added `RD` to F3 HUD (`hud_debug.rs`), and added >32 streaming unit test (`local_session_tests.rs`); needs `cargo test --lib`.
  - README claims WGPU supports up to 128 chunks. Find the bottleneck for values > 32: setting clamp, chunk load/generation radius, mesh cache size, fog/far plane, culling, server view-distance limit, network send radius. Either make larger values really work (within memory/time budgets) or cap the slider at the true effective maximum per renderer/platform so the UI is honest.
  - Acceptance criteria: every selectable value changes the actual loaded/rendered distance (verify via the F3 overlay chunk statistics), or the maximum equals the effective maximum.

- [~] **P2-05 — WASM: "Quit Game" should close the page**
  - *Status:* Added localized quit confirmation dialog + post-quit fallback screen (`web/{index,embed}.html`, `web/style.css`, `web/app.js`), awaited IndexedDB commit (`web/storage.js`), and cancel-safe WASM quit persistence (`src/app/menus/pause.rs`, `src/app/progress.rs`, `src/platform/web/mod.rs`); needs `cargo check --target wasm32-unknown-unknown --lib` and Chrome/Firefox test.
  - Web build (`src/platform/web.rs`, `web/`). "Quit Game" shows a confirmation prompt, saves the world, then closes the tab. Browsers only allow `window.close()` for script-opened tabs, so add a fallback: navigate to `about:blank` or show a "You can close this tab now" screen. Other platforms' quit behavior unchanged.
  - Acceptance criteria: works in current Chrome and Firefox; no data loss.

---

## 6. P3 — Server configuration, logging, commands

- [~] **P3-01 — Server properties framework** (do before P3-02, P3-03, P4-03)
  - *Status:* Added typed/commented schema & in-place migration (`src/features/net/server/properties.rs`), integrated `ServerConfig::load_or_create_with_raw` (`config.rs`) with validation warnings + defaults, updated root `/server.properties`, and added migration/validation unit tests; needs `cargo test --lib`.
  - `server.properties` exists in the repo root and is read by `src/bin/rustcraft-server.rs`. Make loading typed with defaults, comments, validation (clear warning + default on bad values), and **auto-append missing keys with comments to an existing file** without changing user values. Defaults preserve current behavior. Update the packaged copy used by `scripts/build_server.sh`.
  - Acceptance criteria: an old `server.properties` is upgraded in place; unit tests for parsing/migration.

- [~] **P3-02 — New `server.properties` options** `Depends on: P3-01`
  - *Status:* Implemented & enforced all options (`spawn-mobs`, `enable-weather`, `do-daylight-cycle`, `enable-explosions` [disables both block & entity damage], `enable-rether`, `enable-quests`, `enable-minimap`, `enable-death-messages`, `platform-filter-mode`/`platform-filter-list`, `auto-save-interval-secs`, `hide-ping-logs`, multi-line `welcome-message`) across `ServerConfig`, `ServerCore`, `protocol` (`Handshake.platform`, `ServerFeatures`), and client UI/hotkeys (`app/gameplay/{hud_debug,chat_shortcuts,net_sync,net_sync_events,movement}.rs`, `progress.rs`) + unit tests (`p3_tests.rs`); needs `cargo test --lib`.
  - Add and enforce (keys suggested; follow existing naming):
    - toggle mob spawning
    - toggle weather (`src/features/world/weather.rs`)
    - toggle time progression / day-night cycle
    - toggle explosions (TNT and Reaper/creeper-style explosions; document whether block damage, entity damage or both)
    - toggle the **Rether** dimension (portals inert, achievement P4-02 not awarded)
    - toggle quests/Questbook (clients hide the UI)
    - toggle minimap (clients hide/block it)
    - toggle death messages in chat
    - platform allowlist **or** denylist (client reports its platform at handshake: windows/linux/macos/freebsd/android/web/vita…; disallowed clients are rejected with a clear message)
    - world autosave interval
    - hide ping/heartbeat messages in the server console
    - welcome message sent **only to the joining player** (supports multiple lines)
  - Acceptance criteria: each option verifiably changes behavior and is documented by a comment in the generated file; clients receive the relevant flags.

- [~] **P3-03 — MOTD for servers** `Depends on: P3-01`
  - *Status:* Added sanitized 96-char MOTD (`sanitize_motd`), unauthenticated TCP `StatusRequest`/`StatusResponse` (`protocol/`, `net/server/client_io.rs`), UDP LAN + background TCP status polling (`net/discovery.rs`), live MOTD/player-count display in `multiplayer_menu.rs`, and TCP status test (`tests_c.rs`); needs `cargo test --lib`.
  - Add `motd` to `server.properties`, include it in the status/discovery response (TCP ping and UDP LAN discovery in `src/features/net/`) and show it in the multiplayer server list UI. Limit its length; handle formatting safely.
  - Acceptance criteria: changing the property changes what the client shows in the server list.

- [~] **P3-04 — Server log and crash report start with a copy of `server.properties`**
  - *Status:* Added secret redaction (`redact_properties_text`), header injection on start & rotation in `server_log.rs` (`init_server_logger_with_header`), and server crash-report header injection (`core/crash_reporter/{mod,report}.rs`, wired in `net/server/runner.rs`) + redaction unit tests; needs `cargo test --lib`.
  - The first lines of the server log file (`-log`) and of every server crash report (`crash-reports/crash-*.txt`, `src/core/crash_reporter/`) contain the current `server.properties`. Redact secrets (tokens, passwords, DSNs).
  - Acceptance criteria: both start with the properties block; no secrets appear.

- [~] **P3-05 — Server creates its player-list files by default**
  - *Status:* Added `ensure_default_player_list_files` (creates `ops.txt`, `banned.txt`, `banned-ips.txt`, `whitelist.txt` with `#` headers without overwriting) and `BanStore` (`src/features/server/bans.rs`), wired login ban rejection (`client_io.rs`) and `/ban`, `/unban`, `/banlist` (`commands_admin.rs`) + unit tests; needs `cargo test --lib`.
  - On first start the server creates in its working directory the files it needs for player lists, at minimum **`banned.txt`**, plus analogous files for any other player lists it reads or writes (operators, allowlist, banned IPs — check what the server and the command code actually use). Never overwrite existing files; create them empty (or with a comment header only if the parser accepts comments).
  - Acceptance criteria: fresh server directory contains the files after first start; ban/unban still works.

- [~] **P3-06 — Command `/msg`**
  - *Status:* Polished `/msg` (aliases `/tell`, `/w`) in `src/features/server/commands.rs` with private delivery to sender & target only, localized offline/self/usage errors (`locales/{en,pl}.json`), `[WHISPER]` server console audit log, chat Tab-completion (`ui/chat/state.rs`), and unit tests (`p3_tests.rs`, `chat/tests.rs`); needs `cargo test --lib`.
  - `/msg <player> <message>` → private message visible only to sender and recipient (optional aliases `/tell`, `/w` if they fit the command system). Clear errors for unknown/offline player. Tab-completion if the chat has it. Commands live in the chat/command code under `src/features/ui/` and server-side handling in `src/features/net/`; mod-defined commands live in `src/features/modding/`.
  - Acceptance criteria: others never see the message; documented what the server console logs.

- [~] **P3-07 — Dedicated help for every command**
  - *Status:* Created unified `BUILTIN_COMMANDS` registry (`src/features/server/command_help.rs`) with `en`+`pl` description/usage/example keys (`locales/{en,pl}.json`), optional `ModCommandDef.help` (`modding/{types,loader}.rs`) with localized fallback, wired into `server/commands.rs` & `ui/chat/commands.rs`, plus unit test enforcing non-empty EN/PL help for all built-in commands; needs `cargo test --lib`.
  - `/help <command>` shows description, usage and examples for **every** command (e.g. `/help locate`, `/help weather`, `/help effect`), including commands added by mods (mods may provide an optional help string; otherwise show a generic line). Keep help text in one registry so new commands cannot be added without it; add a unit test enforcing non-empty help for all built-in commands. Strings go through locales (en + pl).
  - Acceptance criteria: every built-in command has help; test passes.

- [~] **P3-08 — Command `/locate`** `LARGE` `Depends on: P3-07 (soft)`
  - *Status:* Added deterministic zero-chunk-load structure & time-sliced biome locator (`src/features/world/gen/locate.rs`, all 37 Overworld biomes + `rether_wastes` and 11 Overworld/Rether structures), wired `/locate <biome|structure> <name>` with 3s cooldown, dimension checks, and per-tick stepping (`server/{commands_locate,core,permissions}.rs`), chat Tab-completion (`ui/chat/state.rs`), `en`+`pl` locales, and fixed-seed tests; needs `cargo test --lib`.
  - `/locate biome <name>` and `/locate structure <name>` print coordinates and distance of the nearest match. Biomes: 37 Overworld biomes in `src/features/world/biome.rs` (+ Rether). Structures: desert wells, stone ruins, forest log cabins, coral ruins, villages (+ any Rether structures if present).
  - **M1 — Structures:** use the deterministic structure placement logic (no loading of large regions); bounded radius.
  - **M2 — Biomes:** sample the biome generator on an expanding grid with a hard limit; must **not freeze the tick** (time-slice over ticks or run in a background task); per-player cooldown.
  - **M3 — Polish:** tab-completion of names, dimension handling, permission level, "not found within N blocks" errors, help text (P3-07), locales.
  - Acceptance criteria: correct results for a fixed seed (unit test), no server lag, works in singleplayer, hosted session and dedicated server.

---

## 7. P4 — Features

- [~] **P4-01 — Achievement: survive the first night**
  - *Status:* Added `AchievementId::SurviveFirstNight` (`player/achievements/{catalog,mod,tests}.rs`), achievement tree layout (`ui/achievements_ui/tree.rs`), `en`+`pl` locales, dawn-crossing tracker & night-death disqualifier (`server/{simulation,player_state,core}.rs`), `AchievementProgressSync` (`0xAB`) replication (`protocol/`, `net/client/`, `app/gameplay/net_sync*.rs`), per-player `.ach` server storage (`net/server/{config,client_io}.rs`), and unit tests (`server/p4_tests.rs`); needs `cargo test --lib`.
  - Per player: awarded when the player is still alive at the first dawn after the first night in a world. Add to the existing achievements system (`src/features/player/`, UI in `src/features/ui/`, per-world `.ach` storage), with toast and **en + pl** strings; persisted and synced in multiplayer.
  - Acceptance criteria: awarded once; not awarded if the player died during the night; persists across save/load.

- [~] **P4-02 — Achievement: open a Rether portal**
  - *Status:* Added `AchievementId::OpenRetherPortal` awarded authoritatively to the portal igniter in `server/portals.rs` (blocked when `enable-rether=false`), synced via `AchievementProgressSync` with toast + `.ach` persistence across SP/hosted/dedicated server, `en`+`pl` locales, and unit tests (`server/p4_tests.rs`); needs `cargo test --lib`.
  - Awarded to the player who **activates** a valid obsidian portal (e.g. with `FlintAndSteel`), not for merely entering. Same requirements as P4-01. Not awarded when the Rether is disabled in `server.properties` (P3-02).
  - Acceptance criteria: awarded once at activation; works in singleplayer, hosted session and dedicated server.

- [~] **P4-03 — Tile-based world map mode for the minimap (Google-Maps-style)** `LARGE` `Depends on: P3-01`
  - *Status:* Implemented M1–M4: `64x64` tile pyramid (`zoom 0..=4`) with LRU cache (`512` tiles), selective chunk invalidation, zlib RGB24 compression, and background worker / WASM time-sliced queue (`ui/minimap/tiles.rs`); `MinimapMode::WorldMap` + tiled fullscreen WorldMap pan/zoom (`[T]`/`[G]`/`[Q]`/`[E]`/drag/scroll/gamepad) + persisted `GameSettings` (`worldmap_tile_mode`, `worldmap_chunk_grid`); multiplayer streaming (`WorldMapTileRequest` `0x22` / `WorldMapTileData` `0xAA`) with per-player tile/bandwidth token buckets & `worldmap-max-zoom-out` clamp (`server/worldmap_stream.rs`); `server.properties` options (`enable-worldmap`, `worldmap-full-visibility`, `worldmap-max-zoom-out`, `worldmap-max-tiles-per-sec`, `worldmap-max-bandwidth-kbps`) respecting `enable-minimap`; unit tests (`minimap/{tiles,tests}.rs`, `server/p4_tests.rs`, `protocol/tests.rs`); needs `cargo test --lib`.
  - The game already has a **minimap and a world map** (`src/features/ui/`). **Inspect them first and extend them** instead of adding a parallel system. Goal: a "worldmap" minimap mode rendered as **tiles** with several zoom levels (tile pyramid) that the player can pan and zoom across the whole explored world, in singleplayer and multiplayer.
  - **M1 — Tile renderer:** top-down tiles from chunk data (surface colors, height shading), zoom pyramid, background-thread rendering with cache; only changed chunks invalidate their tiles. Never on the render thread; must also run acceptably on WASM (single-threaded: time-slice).
  - **M2 — Client UI:** pan/zoom (mouse drag + scroll, touch pinch on Android, gamepad on Vita if simple), player marker, coordinates, toggle between minimap and worldmap mode. Settings in `src/core/settings/`.
  - **M3 — Multiplayer streaming:** server sends only requested visible tiles, compressed, with rate limiting, per-client bandwidth caps, client cache, and a hard **maximum zoom-out limit**.
  - **M4 — Server options** in `server.properties`: enable worldmap; whether **every player can see the whole world's map** or only what they explored; max zoom-out; tile request limits. Respect the "minimap enabled" toggle from P3-02.
  - Acceptance criteria: no measurable tick lag with several clients panning; bounded memory and bandwidth; works on desktop, Android and WASM.

---

## 8. Agent notes (shared knowledge — keep ≤ ~15 lines)

- **Environment:** Sandbox lacked `rustc`/`cargo` and `.git`, so implemented `P0`..`P4` items are marked `[~]` until verified locally with `cargo check --all-targets`, `cargo test --lib`, `cargo check --target wasm32-unknown-unknown --lib`, and `cargo check --target aarch64-linux-android --lib`.
- **Android (P0-01):** Dedicated native game thread + `src/platform/android/event_queue.rs`; WGPU (Vulkan→GLES) default on `ANativeWindow` with software fallback and mobile thread/upload caps; needs real-device soak test.
- **World Save (P0-02):** `RUSTCRAFT11` in `src/features/world/codec.rs` + `codec_entities.rs` (`PLX1`/`ENT1`), atomic writes in `src/platform/storage.rs`, server entity persistence in `src/features/server/persistence.rs`.
- **Containers (P0-03):** `src/features/server/sim_interact.rs` + `simulation.rs` (`explode`) drop chest/furnace contents and close open viewer GUIs (`inventory_containers.rs` / `app/containers/chest_furnace.rs`).
- **Multiplayer Menus & Movement (P1-01/02/06):** `src/app/gameplay/net_sync.rs` (`tick_multiplayer_in_menu`), `src/features/physics/movement.rs` (`move_flying_player_with_collision`), `src/features/server/movement_auth.rs`, `src/features/world/portals.rs` (`PortalLink::transform_velocity`).
- **Chest Rendering (P1-03):** WGPU async readback copies frame `N-1` (`src/platform/wgpu/render.rs`), so `Renderer::active_overlay_camera_and_vp` syncs software overlays (`src/features/rendering/software/{state,world}.rs`); WGPU shaders now output `clip.w` depth (`1 / position.w`), and `World::sample_block_lights` lights chest lids across software/WGPU/WebGL/GXM.
- **Container Cursor Drop (P1-04):** `RustCraftApp::drop_held_cursor_item` (`src/app/containers/mod.rs`) wired to outside-panel LMB/RMB in `inventory.rs`, `chest_furnace.rs`, `villager.rs` using `panel_rect()`/`is_point_inside_ui`.
- **Crops & Saplings (P1-05):** `Chunk::crop_stage_at`/`set_crop_stage` (`0..=7`) share `Chunk::fluid_meta` (`src/features/world/chunk.rs`, `meshing/shapes/foliage.rs::emit_crop`), growth/BoneMeal in `server/{sim_blocks,sim_interact}.rs`, harvest/leaf drops in `server/{block_drops,sim_leaves,inventory_use}.rs`.
- **Portal Mobs (P1-07):** `server/entities_tick.rs` adds creative observer anchors at linked portals; `RustCraftApp::portal_mob_manager` syncs/swaps opposite-dim mobs; rendered inside portal passes in software (`portal.rs`), WGPU (`wgpu/{upload,render}.rs`), and WebGL2 (`webgl/passes.rs`). GXM parity missing for portal mobs.
- **Rain Audio (P1-08):** `src/app/gameplay/vitals.rs` checks sky exposure; `AudioEngine` smooths `rain_gain` (`SetAmbientRainGain`).
- **P2 Polish (P2-01..P2-05):** Settings UI (`settings_ui.rs`) reserves arrow/text zones with 2-line wrap/scale fallback; `master_volume` default `0.5 -> 0.4`; `fire_timer` replicated in `PlayerVitalsSync` with water extinguish & dual-sheet fire overlay; render-distance `16`/`32` clamps lifted to `max_render_distance()` (up to 128) with dynamic `LocalServerSession` cap & bounded chunk streaming; WASM quit confirms, saves to IndexedDB, closes tab or shows fallback.
- **P3 Server & Commands (P3-01..P3-08):** Typed/migrating `server.properties` (`net/server/properties.rs`), client `Handshake.platform` + `ServerFeatures` (`0xA9`), unauthenticated TCP `StatusRequest`/`StatusResponse` (`0x21`/`0xA8`) + MOTD UI, redacted `server.properties` headers in `server_log.rs` & `crash_reporter`, default player-list files & `BanStore` (`server/bans.rs`), unified localized `/help` registry (`server/command_help.rs`, `locales/{en,pl}.json`), polished `/msg` (`[WHISPER]` audit log), and deterministic/time-sliced `/locate` (`world/gen/locate.rs`, `server/commands_locate.rs`, Tab-completion in `ui/chat/state.rs`).
- **P4 Features (P4-01..P4-03):** `SurviveFirstNight` & `OpenRetherPortal` achievements (`player/achievements/`, `server/{simulation,portals,p4_tests}.rs`, `0xAB` sync, per-player `.ach` on server); tile-pyramid WorldMap & `MinimapMode::WorldMap` (`ui/minimap/{tiles,radar,worldmap}.rs`, `server/worldmap_stream.rs`, `0x22`/`0xAA`, `enable-worldmap`/`worldmap-*` properties, `GameSettings` persistence). All roadmap phases P0–P4 implemented pending local `cargo check`/`cargo test`.

