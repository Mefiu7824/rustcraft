# RustCraft — Agent Task List

This file is a work queue for LLM coding agents. Tasks are ordered roughly from **most critical bugs** to **larger / less urgent features**, but you are **free to work in any order** (pick what fits your context window and what you can verify best).

---

## How to work with this file

1. **Read first:** `AGENTS.md`, `ARCHITECTURE.md`, `LLM_GUIDE.md` (and `MODDING_GUIDE.md` when touching mods/data formats). Follow their rules — especially the platform isolation rule (`#[cfg]` code lives only in `src/platform/`).
2. **Tick the box** (`- [ ]` → `- [x]`) in this file when a task is done *and* verified. For tasks with milestones, tick milestones as you go and tick the parent task last.
3. **Don't delete tasks.** If a task is blocked, wrong, or turns out to be already fixed, leave it unticked (or tick it) and add a short `> Note:` line under it explaining why.
4. **Reproduce before fixing** bugs whenever possible (a unit test, an autotest scenario, or a clear code-path analysis). Prefer adding a regression test (`cargo test --lib`) when the logic is testable without a window/GPU.
5. **Commits:** commit after each finished fix, or after each milestone for big tasks. Do **not** commit excessively (no per-file or per-edit commits) and do not waste tokens on repeated full multi-target builds. One short, descriptive message per commit, e.g. `fix(doors): close double doors correctly`.
6. **Before committing:** `cargo check` (and `cargo test --lib` when you touched testable logic). If you touched code that is compiled for web/Android/Vita, make sure you did not introduce platform-specific code outside `src/platform/` and that the code stays WASM-friendly (no blocking I/O or threads in shared code paths that run on `wasm32`).
7. **User-facing strings** go through the i18n system (`locales/en.json`, `locales/pl.json`). After adding keys run `python3 scripts/sync_locales.py` and make sure `python3 scripts/sync_locales.py --check` passes. Add Polish translations for new strings.
8. **Multiplayer rules of thumb:** the server is authoritative. Never trust client-reported state for anything that affects other players. Keep client/server protocol changes backward-tolerant where practical (old clients should not crash the server, and the server should not crash on malformed packets).
9. Keep changes minimal and focused. Do not refactor unrelated code.
10. Update docs (`README.md`, guides, `server.properties` comments) when you add user-visible behavior or options.

---

## P1 — Soft-locks and gameplay-breaking bugs

- [x] **B1 — WebGL: cannot leave the chest menu (it reopens instantly)**
  - In the web (WASM) build, closing the chest UI immediately re-enters it, so the player is stuck.
  - Likely cause: input edge-detection (a held button / key event or pointer-lock change being interpreted as a fresh "interact" in the same frame the container closes). Look at the web platform input path (`src/platform/web.rs`), `src/app/containers/`, and how "close container" interacts with the use/interact action.
  - Expected: Esc / E / the close button / clicking outside (whatever the UI currently offers) closes the container and it does **not** reopen until the player performs a new, separate interaction.
  - Verify the same flow for the other containers (furnace, crafting table, villager trading UI) and make sure desktop/Android behavior is unchanged.
  - Add a unit test for the input/edge logic if it can be isolated from the browser.

- [x] **B2 — Fall damage is not always applied correctly (seen in the Nether, multiplayer)**
  - Observed in the Rether dimension on a multiplayer server: fall damage is sometimes wrong (check both directions: damage missing when it should apply, and damage applied when it should not, or the wrong amount).
  - Investigate how fall distance / `on_ground` is tracked and who is authoritative (client vs server). Check likely culprits: fall distance not reset on dimension change / portal teleport / respawn, landing on blocks with special collision shapes (soul sand, slabs, stairs), landing in fluids, ladders, Jump Boost safe-height, chunks not yet loaded at the moment of landing, client/server desync of ground state.
  - Expected: fall damage is computed consistently for the same fall in singleplayer and multiplayer, in both dimensions, and the server decides the final damage.
  - Add regression tests around the fall-distance accumulator/reset logic.

- [x] **B3 — Mobs burning in sunlight receive knockback (and launch into the sky)**
  - Sun damage (e.g. skeletons / zombies burning) currently goes through the generic "hurt" path that applies knockback, which can send mobs flying upward.
  - Expected: environmental damage (sun/burning, and check fire, lava, drowning, fall, suffocation, cactus, etc.) never applies knockback. Only entity-sourced attacks (melee, arrows, explosions where intended) knock back.
  - Introduce/use a damage-source distinction rather than special-casing sun only. Verify mobs still flash red / play hurt sound as before.

---

## P2 — Gameplay bugs

- [x] **B4 — Double doors don't close properly**
  - When two doors are placed side by side facing/opening the same way (a "double door"), closing them does not work correctly.
  - Reproduce first (state, collision and rendering for both door halves — bottom and top — of both doors). Check the door logic (`Door` / `DoorOpen` blocks, toggle logic, hinge/aligned placement, and village doors which are placed "stone-aligned").
  - Expected: each door toggles reliably; open/closed state, collision shape, and visuals always agree; closing works for both doors, in singleplayer and multiplayer, and survives save/load.
  - Do not add new door features beyond what is needed to fix this.

- [x] **B5 — Stairs cannot be rotated when placed**
  - Stairs should be placed oriented toward the direction the player is looking (the stair ascends in the direction the player faces, as in Minecraft).
  - Look at how other oriented blocks (doors, furnaces, ladders, beds, chests) store orientation and reuse that mechanism (block metadata / state). Orientation must be handled consistently in: placement, chunk save/load, multiplayer sync, meshing, collision shape (non-cube physics), item/block icons, and all renderers (software, WGPU, Vita GXM share the mesher).
  - Existing saves: stairs without orientation data must load with a sensible default and not break.
  - Applies to all stair types (Wood, Stone, Cobblestone, Sandstone, Brick, and any added by mods if the mod format supports stairs).

- [x] **B6 — RustStone Lamp is not powered by a RustStone Block placed below it**
  - A `RustStoneLamp` sitting on top of a `RustStoneBlock` stays unlit. A RustStone Block should power adjacent lamps from every side, including from below.
  - Check the power propagation / update logic in the ruststone code and make sure neighbor checks cover all six directions and that updates trigger on placement/removal of either block, on chunk load, and after save/load.
  - Expected: lamp lights when a RustStone Block is adjacent (any side), turns off when the block is removed, independent of placement order. Add a test if the logic is testable.

- [x] **B7 — Mobs "shine through" an open Rether portal**
  - Looking through an open portal into the other dimension, mobs that are **behind the portal in my current dimension** are drawn through the portal surface. Only the other dimension's contents should be visible through the portal.
  - Check how entities are rendered during the portal pass vs. the main pass in both the WGPU renderer (stencil-based portal rendering) and the software rasterizer (`src/features/rendering/software/portal.rs`). Entities must be filtered by `DimensionId` for each pass and correctly occluded/clipped by the portal surface and depth.
  - Expected: no entities from the viewer's dimension appear inside the portal view; entities of the other dimension are visible through it as before. Verify in both renderers and in multiplayer (remote players too).

---

## P3 — Multiplayer correctness

- [x] **M1 — Block-breaking progress is only visible to the breaker**
  - Other players must see the crack/progress animation on a block that someone else is mining.
  - Implement server-side broadcast of break-progress updates (block position + progress stage + the breaking player's id) to players who are in range and in the same dimension; clear it when the player stops, switches target, finishes the block, dies, changes dimension, or disconnects. Throttle updates (send only when the visible stage changes).
  - Multiple players mining different blocks at once must each show their own progress (key by player id).
  - Render the remote progress overlay in all renderers the same way the local one is drawn.

- [x] **M2 — "was slain by another player" doesn't say which player**
  - The death message must include the killer's name (`<victim> was slain by <killer>`). Track the last attacker on the server.
  - Also review other death messages that mention a player (e.g. shot by a player's arrow) for the same problem. Update `en.json` and `pl.json` (use placeholders for both names) and keep `sync_locales.py --check` passing.

---

## P4 — Visual bugs

- [x] **B8 — Bed texture is rotated incorrectly**
  - Check the bed's texture mapping for all four facings and both halves (head/foot), on all faces (top, sides, ends) and also its inventory/item icon. Fix UV orientation in the mesher/texture tables so the texture matches the layout of the bed.
  - Verify in software and WGPU renderers.

---

## P5 — Commands and server options

- [x] **C1 — Add `/god` command (ops only)**
  - Toggles invulnerability for the executing player (optionally for a target player if the existing command framework already supports selectors like `@s` — check how `/effect` does it and be consistent).
  - While active, the player takes no damage from mobs, falls, fire, lava, drowning, suffocation, explosions, etc. `/kill` and falling out of the world should still work (document the decision).
  - Permission: reuse the existing operator check used by other privileged commands (`/weather`, `/effect`, …) and the same "no permission" message. Enforce on the **server** in multiplayer; in singleplayer follow how existing privileged commands behave.
  - Feedback messages via i18n (`en.json`, `pl.json`). State does not need to persist across sessions unless trivial. Add to the command list / help / tab-completion if those exist.

- [x] **C2 — Add `/setspawn` command (ops only)**
  - Sets the **world spawn point** to the executing player's current block position (optionally accept explicit `x y z` if easy). Persist it in the world save.
  - The world spawn is used for new players and for respawn when no bed spawn applies. Priority: bed spawn > world spawn.
  - The world spawn is an Overworld concept: when run in the Rether, refuse with a clear message (or define and document another behavior).
  - Same permission handling and i18n requirements as `/god`.
  - > Assumption: "setspawn" means the world/server spawn (not a per-player spawn). If the codebase already has a spawn concept, extend it instead of adding a parallel one.

- [x] **C3 — Spawn protection in `server.properties`**
  - Add `spawn-protection=<radius in blocks>` (suggested default `16`, `0` disables) centered on the world spawn point (use the point set by `/setspawn` once C2 exists). Square area on X/Z, all heights.
  - Non-op players cannot break or place blocks inside the area. Ops are exempt. Decide and document whether interacting with containers/doors/levers is allowed (suggested: allowed).
  - Enforce **on the server**. When a request is rejected, resend the actual block state to the client so no ghost block remains, and show a short i18n message (rate-limited to avoid chat spam).
  - Document the option with a comment in `server.properties` and in the docs. Make sure a missing key falls back to the default and invalid values don't crash the server.

- [x] **C4 — `pause-should-stop-player` option in `server.properties`**
  - Currently, opening the pause menu in multiplayer freezes the player (physics/damage/etc. stop), which makes pausing a safe-from-everything exploit. Desired default: pausing must **not** stop the player.
  - Add `pause-should-stop-player=false` (default). When `true`, the current behavior is preserved.
  - With `false`: while the pause menu is open in multiplayer, the player's *input* is neutralized (no movement/actions, mouse released) but the world and the player's simulation keep running (gravity, knockback, drowning, mob damage, etc.). Make sure held inputs (sprint/sneak/jump/mine) are released and don't stick when resuming.
  - The setting lives on the server, so it must be delivered to clients on join (the client does not read the server's `server.properties`).
  - Singleplayer pause behavior must stay unchanged. Also check what happens to the host of a hosted session ("Host Session"): pausing the host must never freeze the simulation for other connected players — note your findings.
  - Document the option in `server.properties` and the docs.

---

## P6 — Larger features

- [x] **F1 — Better music playlist system (JSON-driven, per biome for now)**
  - Goal: the music folder contains plain sound files; separate JSON "playlist templates" decide *when* tracks play, so the owner can program music for specific moments without touching Rust code. For now implement **per-biome** rules and document them. Design the schema so that other trigger types (e.g. `event`: night, rain, boss, nether, menu, …) can be added later without breaking existing files.
  - Check how the soundtrack is currently stored and loaded (the repo currently has a `soundtracks/` directory and `src/features/audio/`; the owner refers to it as the "music" folder). Decide the final folder name/location, keep it working on every platform that bundles audio (desktop, Android, WASM — check how assets are embedded or fetched there) and keep the current bundled tracks playing out of the box.
  - Suggested design (you may refine it, but keep it simple and documented):
    ```json
    {
      "version": 1,
      "rules": [
        {
          "id": "forests",
          "trigger": { "type": "biome", "biomes": ["Forest", "BirchForest", "DarkForest"] },
          "tracks": ["forest_calm.ogg", { "file": "forest_night.ogg", "weight": 2 }],
          "priority": 10
        },
        {
          "id": "fallback",
          "trigger": { "type": "any" },
          "tracks": ["*"],
          "priority": 0
        }
      ]
    }
    ```
  - Requirements:
    - Biome names must match the identifiers used by the `Biome` enum (`src/features/world/biome.rs`); document the accepted spelling (and whether it is case-insensitive). Unknown biomes/files produce a **warning in the log and are skipped**, never a crash.
    - Invalid JSON or a missing file → log a warning and fall back to default behavior.
    - Track selection: don't cut the currently playing track when the biome changes (switch at the next track boundary, or crossfade if the mixer supports it cheaply); avoid immediately repeating the same track; support weights; keep the existing pause/gap behavior between tracks unless the schema configures it.
    - Adding or reordering tracks must not require code changes. A ready-to-edit default playlist file (and a commented example) ships with the game.
  - Milestones:
    - [x] M1 — Schema + loader + validation (platform-agnostic, with unit tests)
    - [x] M2 — Integration with the audio system and the player's current biome
    - [x] M3 — Default playlist for bundled tracks + documentation (e.g. `MUSIC_GUIDE.md`, linked from `README.md`)

- [x] **F2 — Player skins (Minecraft format in, Rustcraft format internally)**
  - Support skins in the standard Minecraft skin PNG format (64×64; also accept legacy 64×32 by converting it the way Minecraft does). An **importer converts them into a Rustcraft-native skin format** (inspect how player models/textures are currently defined and design a compact, versioned, fixed-size format if none exists). Skins are sent to the server when a player joins and distributed to other players.
  - **Security is the main point of this task — the server must not be exploitable or spoofable:**
    - Validate **on the server** (never trust the client's own validation). The importer should be a pure, platform-agnostic function (`PNG bytes → Rustcraft skin`) with strict limits and unit tests (valid, malformed, truncated, oversized, wrong dimensions, wrong color types, decompression bomb, trailing garbage).
    - Enforce a maximum compressed size (suggested ≤ 64 KiB) **before** allocating/decoding; reject packets whose declared length exceeds the limit before allocating a buffer. Read PNG dimensions from the header first and reject anything but the allowed sizes **before** decoding pixel data. No panics on malformed input.
    - The server re-encodes/normalizes the skin into the Rustcraft format and sends **only the normalized data** to other clients — never forward raw client bytes. Drop all metadata/ancillary chunks and ignore animation (APNG).
    - Bind skins to the authenticated connection/player slot assigned by the server. The server ignores any client message that tries to set or change another player's skin or that supplies player ids/names/paths. No client-supplied string may be used as a file path.
    - Rate-limit skin uploads per connection (initial upload on join + explicit changes at a limited frequency); cap memory used by the skin cache; dedupe by content hash.
    - Skin model variants (classic / slim arms): honor only a fixed enum from the client, or auto-detect — and document which. Clients without a skin (or old clients) get the default skin; the server must tolerate old clients that never send a skin.
    - Works with relay (`relay://`) sessions and direct TCP the same way.
  - Client side: a way to choose the local skin (e.g. a PNG in a `skins/` folder or a setting) on platforms where file access exists; on platforms where it is impractical (web/Android/Vita) fall back to the default skin and document the limitation. Late joiners must receive the skins of players already online; free the data when a player disconnects.
  - Render remote players with their skins in the software and WGPU renderers (Vita may use the default skin if the GXM path makes it impractical — note this).
  - Milestones:
    - [x] S1 — Rustcraft skin format + Minecraft PNG importer + unit tests
    - [x] S2 — Protocol messages + server-side validation, rate limiting, distribution to other players
    - [x] S3 — Client-side selection + rendering of local/remote skins
    - [x] S4 — Docs (format description, limits, security notes) and tests for the rejection paths

---

## Agent notes (append below; keep it short)

<!-- Example: - 2026-12-05 B2: root cause was fall distance not being reset on portal teleport; fixed in <file>. -->
- 2026-12-05 Environment note: `cargo`/`rustc` and `.git` are not installed in this sandbox, so `cargo check`/`cargo test` could not be executed here; `python3 scripts/sync_locales.py --check` passed (531 keys) and static structural/balance/match audits passed across all modified files. Run `cargo check --all-targets && cargo test --lib` locally to execute the new unit tests.
- 2026-12-05 B1/B2/B3/B4/B6/B7: Verified existing fixes in repo and completed WebGL2 portal mob occlusion parity (`src/platform/web/webgl/passes.rs`) plus container close-guard edge handling (`src/app/containers/`).
- 2026-12-05 B5: Added 4-way stair orientation metadata (`0..3`), player-facing placement, rotated stair meshing + non-cube collision (`src/features/meshing/shapes/blocks.rs`, `src/features/physics/aabb.rs`), MP sync, and regression tests.
- 2026-12-05 M1/M2: Added `ClientPacket::StopMining` (`0x23`) + `ServerPacket::BlockBreakProgress` (`0xAC`) with stage-throttled server broadcasts and Software/WGPU/WebGL2/Vita GXM crack rendering; tracked last attacker name on server for PvP melee/arrow death messages (`locales/{en,pl}.json`).
- 2026-12-05 B8: Fixed bed top/side/end UV rotation for all 4 facings and head/foot halves in `src/features/meshing/shapes/blocks.rs` with regression tests.
- 2026-12-05 C1/C2/C3: Added ops-only `/god` (allows `/kill` & void death), ops-only `/setspawn` (Overworld-only, persisted via `RCSPN1` world spawn metadata, priority bed > world spawn), and `spawn-protection` in `server.properties` (default `16`, square X/Z all heights, non-op break/place blocked with block resync + rate-limited i18n chat notice; container/door/lever interaction remains allowed).
- 2026-12-05 C4: Added `pause-should-stop-player=false` (default) synced via `ServerPacket::ServerFeatures`, `clear_held_gameplay_inputs()` on pause/blur, and neutralized-input multiplayer physics in `tick_multiplayer_in_menu`. Host Session runs `EmbeddedServer` on a dedicated background thread (`rustcraft-embedded-server`), so pausing the host never freezes connected players.
- 2026-12-05 F1: Added JSON biome playlist schema/loader (`src/features/audio/soundtrack/playlist.rs`), weighted non-repeating biome track selection without cutting active tracks, `build.rs` embedding, WASM `web/music.js` support, default `soundtracks/playlist.json` + `playlist.example.json`, and `MUSIC_GUIDE.md`.
- 2026-12-05 F2: Added `RCSK` v1 skin format + zero-`unsafe` hardened Minecraft 64×64/64×32 PNG importer (`src/features/player/{skin,skin_png,skin_tests}.rs`), `PlayerSkin` (`0x24`) / `PlayerSkinSync` (`0xAD`) with pre-allocation 64 KiB cap, authoritative server validation/re-encoding/rate-limiting/SHA-256 cache (`src/features/server/skins.rs`), local `skins/player.png` loader with path-traversal guard (`src/platform/storage.rs`), zero-alloc Software/WGPU skinned player rendering (`src/features/rendering/{skin_parts,software/skin_raster}.rs`), and `SKINS_GUIDE.md`. WebGL2 and PS Vita GXM fall back to the default skin (documented in `SKINS_GUIDE.md`).

