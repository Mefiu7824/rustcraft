# Rustcraft — Bugfix & Polish Plan (for LLM agents)

This file is a task list for LLM coding agents. Work through it **from top to bottom**, tick the checkbox (`- [x]`) of every task you finish, and commit the tick together with the fix.

Tasks are numbered strictly by priority: security/stability first, then gameplay-breaking bugs, then multiplayer visibility, server options, polish, and finally content. Where one task depends on another, it is stated explicitly (**Depends on: #N**) and the dependency always comes earlier in the list. If you must deviate from the order (e.g. blocked), pick the nearest independent task.

---

## 0. Ground rules (read before touching code)

1. **Read first:** `AGENTS.md`, `ARCHITECTURE.md`, `LLM_GUIDE.md`. Follow the architecture rules there. All platform/OS/GPU `#[cfg]` code stays in `src/platform/`; gameplay lives in `src/features/`, `src/app/`, `src/core/`.
2. **Verify the code, not this file.** File/module hints below are guesses based on the README layout. Search the repo (`rg`) to find the real location before editing. If a task's premise turns out to be wrong (already fixed, lives elsewhere), say so in the commit message and tick it.
3. **Renderers:** rendering changes must work in both the software rasterizer and the WGPU renderer. Do not break the PS Vita GXM build; if a change cannot be mirrored there, keep it behind a capability check and say so in the commit message.
4. **Multiplayer:** client and server share a protocol (`src/features/net/`). When you add or change packets, update both sides, keep singleplayer/host mode working, and do not break old saves.
5. **server.properties:** every new option needs (a) a default that preserves current behavior unless the task says otherwise, (b) a comment/description in the shipped `server.properties`, (c) tolerant parsing (missing or invalid value → default plus a log warning). Never crash on a bad value.
6. **Localization:** every new user-facing string goes into `locales/en.json` and `locales/pl.json`. Run `python3 scripts/sync_locales.py --check` before committing.
7. **Controls:** new or changed bindings go through the existing controls system (`src/core/controls/`, `controls.json`) so they are rebindable. Update the controls table in `README.md` if defaults change.
8. **Tests:** run `cargo test --lib` and make sure the project still builds. Add unit tests where logic is testable (rate limiting, sleep percentage, world border math, password checks, interpolation, item merging).
9. **Commits:** commit after each fix, or after each milestone for large tasks (e.g. equipment replication). No commit per tiny edit, no long messages. One short line plus the task number (e.g. `fix: merge ground items, no kick on pickup spam (#1)`).
10. **Scope:** do not refactor unrelated code. If you find another bug, add one line under "Discovered issues" at the bottom instead of fixing it.

---

## A. Critical — server stability, exploits, security

- [x] **#1 Item flood on the ground kicks players (chunk-ban risk)**
  - Problem: when many dropped items lie around a player who has no inventory room, the server kicks that player. An attacker can abuse this to make a spot permanently un-enterable ("chunkban").
  - Target: (1) nearby dropped items of the same type merge into stacks up to the max stack size (Minecraft-style: merge within a small radius, only when the stack is not full); (2) a full inventory must never cause a kick or packet flood — the player just doesn't pick items up and no per-item packets are sent for failed pickups; (3) cap item entities per chunk/area with oldest-first despawn as a safety net; (4) item entity updates are batched/throttled so a big pile cannot exceed the packet limit.
  - Done when: spawning several hundred items near a player with a full inventory causes no kick, items merge, and a unit test covers merge logic.

- [x] **#2 Fast mining gets players kicked; players stuck in a block cannot rejoin**
  - Problem: a diamond pickaxe breaks blocks so fast that the server's rate limits kick the player. Also, if a player disconnects while stuck inside a block, they cannot rejoin because "packet flood detected" fires.
  - Target: rate limits must reflect what is legitimately possible (block-break actions per tick/second derived from tool speed, with headroom and burst allowance), not a fixed low number. Rejoining while embedded in a block must work: the server relocates the player to the nearest free space instead of flooding/kicking. Find which packets are spammed on join in that situation (likely position corrections) and stop the loop.
  - Done when: continuous mining with the fastest tool (and instantly-breakable blocks like dirt) never kicks, and a player saved inside a solid block can rejoin and is relocated.

- [x] **#3 Packet-flood kick when looking around fast while holding break**
  - Problem: moving the view rapidly while holding the break button starts breaking many blocks in quick succession → flood of packets → kick.
  - Target: the client sends "start breaking" only when the targeted block actually changes, and coalesces/throttles rotation and break-state packets to the tick rate. The server limit must tolerate legitimate bursts (see #2).
  - Done when: spinning the camera wildly while holding LMB over many blocks never triggers a kick on a default server.

- [x] **#4 Per-player passwords + `enforce-passwords`**
  - Today there is an "op password". Rename it everywhere (property key, in-game text, docs, locales) to **`player-password`**, and describe it in `server.properties` as protecting against **impersonation** (someone joining with another player's nickname). Keep reading the old key as a deprecated alias so existing configs keep working (log a warning).
  - New option **`enforce-passwords`** (default `false`, keeping current behavior):
    - When `true`, every player must supply a password in addition to their nickname.
    - The first successful join of a nickname *binds* it to the password used. From then on that nickname can only join with the same password. Store only a salted hash, never plaintext; reuse hashing already in the codebase, otherwise a standard password hash/KDF.
    - When `false`, behavior stays as before.
  - Never log passwords; avoid sending them in cleartext over unencrypted direct TCP if a hashing/challenge step fits the existing protocol.
  - Done when: unit tests cover first-join binding, wrong-password rejection, the old-key alias and `enforce-passwords=false`.

- [x] **#5 Airborne anticheat is slightly too sensitive**
  - Problem: the airborne/fly check flags legitimate play (small false positives).
  - Target: loosen thresholds *a little* ("just a tiny bit"): tolerate jump apex, step-ups, slabs/stairs, lag spikes, knockback, ladders, water/lava exits, Jump Boost and tick jitter. Prefer accumulating violations over a short time window instead of reacting to a single tick. Keep thresholds as named constants (they get wired to config in #6).
  - Done when: normal jumping, parkour over stairs and Jump Boost never trigger it; real flying without permission still does.

- [x] **#6 Anticheat configurable in server.properties** — Depends on: #2, #3, #5
  - Target: add options such as `anticheat` (master on/off), `anticheat-airborne-tolerance`, `anticheat-speed-tolerance`, `anticheat-max-packets-per-second` (and any other existing check with a threshold), plus an action policy if one already exists (kick / log / setback). Defaults = current behavior after #2, #3, #5.
  - Done when: every anticheat/rate-limit check reads its limits from one config struct filled from `server.properties`; `anticheat=false` disables enforcement.

- [x] **#7 Position desync after another player reconnects**
  - Problem: sometimes after a player reconnects, other clients show them at a stale/wrong position.
  - Target: on disconnect, remove the player entity (and its interpolation buffers) on every client; on reconnect send a full spawn packet with current position/rotation/equipment; reset interpolation state when an entity with the same name/ID reappears; handle a reconnect arriving before the old session is fully cleaned up.
  - Done when: rapid disconnect/reconnect (including while moving) always yields the correct position for observers.

---

## B. Major gameplay bugs

- [x] **#8 Crafting sometimes only works after reopening the crafting UI**
  - Target: the crafting result is recomputed on every change to the grid (place, remove, shift-click, drag, taking the result) in both the 2×2 inventory grid and the 3×3 crafting table, in singleplayer and multiplayer. No stale result state.

- [x] **#9 Furnace progress does not update live**
  - Problem: with the furnace UI open, burn/smelt progress doesn't refresh; you must close and reopen it or wait for a whole item to finish.
  - Target: the open furnace screen reads live state every frame (singleplayer) and receives periodic state updates from the server while open (multiplayer; sent only to viewers, throttled, only when values change). Slot changes also appear live.

- [x] **#10 Container screens pause the game even when pausing is disabled**
  - Problem: with the server option that says pause must *not* pause the game, the pause menu respects it, but container screens (inventory, chest, furnace, crafting…) still pause.
  - Target: container/inventory screens follow the same setting as the pause menu. In multiplayer none of them may freeze the simulation. Check singleplayer and hosted sessions and the semantics of the existing option.

- [x] **#11 Cannot place blocks in lava**
  - Target: placing blocks and other placeable items into lava (source or flowing) replaces the fluid, same as water. Verify water too, and that fluid updates and lighting recalculate afterwards.

- [x] **#12 Torch in offhand can't be placed while a tool is in the main hand**
  - Target: right-click first tries the main hand; if the main-hand item has no use/place action on the target, fall back to the offhand item (Minecraft behavior). A tool in the main hand must never block offhand placement. Same in singleplayer and multiplayer (including server-side validation).

- [x] **#13 Saplings apparently never fully grow**
  - Target: find and fix whatever stops growth (random-tick coverage, chunk not ticked, light requirement, space check blocked by own leaves, growth state not saved, etc.). Saplings reliably become trees in reasonable time under valid conditions, also after save/load and in multiplayer. Add a test or autotest that grows a sapling.

- [x] **#14 You can sleep while monsters are nearby**
  - Target: sleeping is refused when a hostile mob (zombie, skeleton, reaper, spider unless passive in daytime…) is within a radius of the bed (Minecraft-like, e.g. ~8 blocks horizontally / ~5 vertically; make them constants). Show a localized message ("You may not rest now, there are monsters nearby"). Server-authoritative.

- [x] **#15 `Ctrl+Q` should drop the whole stack**
  - Target: `Q` drops one item, `Ctrl+Q` drops the entire selected stack, from the hotbar and (if `Q` already works there) while hovering an inventory slot. Rebindable; update README.

- [x] **#16 F5 (and other hard-coded keys) cannot be rebound**
  - Target: every key currently hard-coded (F5 quick-save and any others you find, e.g. F1–F4) goes through the controls system and appears in the rebind menu. Defaults unchanged.

---

## C. Multiplayer visibility & replication

- [x] **#17 Armor covers the whole skin ("diamond-man")**
  - Problem: equipped armor renders as an opaque full-body replacement.
  - Target: armor is an overlay slightly larger than the body parts (inflated cuboids) with per-piece armor textures, covering only the right parts (helmet→head, chestplate→torso+arms, leggings→upper legs, boots→feet). The skin stays visible where no armor is worn and there is no z-fighting. Applies to the local player (third person, if present) and to remote players (#18).

- [x] **#18 Show other players' held items and armor** — Depends on: #17 *(milestone commit after the protocol part, another after rendering)*
  - Problem: you can't see what other players hold in hand, nor their armor.
  - Target: replicate equipment (main hand, offhand if rendered, 4 armor slots) from server to observers on spawn and on change (not every tick). Render the held item in the right hand (and offhand if feasible) of the remote player model, and armor via #17, in both renderers.
  - Done when: two clients see each other's held items and armor and swapping/equipping updates instantly.

- [x] **#19 Portals: visibility and hittability through an open portal**
  - Interpretation (verify against the code):
    - Players on the **other side** of the portal (in the destination dimension rendered through it) must be visible through it. Mobs seen through the portal are currently not rendered — keep that exactly as is.
    - While looking through an open portal, do **not** draw nametags of players in the viewer's own dimension (they leak through the portal view), and do **not** allow attacking same-dimension players through the portal. Melee/ray targeting through the portal considers only entities belonging to the dimension actually rendered at that point.
  - Entity data for the other dimension is sent only to clients near a portal (players only, small bandwidth).
  - Done when: from each side you see the player on the other side, nametags don't bleed through, and hits can't cross the portal plane unless the target really is in the same space.

---

## D. server.properties features

- [x] **#20 Sleep percentage — not everyone must be in bed** — Depends on: #14
  - Target: option `sleep-percentage` (integer 0–100), default **50**. Count only overworld players (ignore spectators/AFK if those exist). When the threshold is met, skip the night with the existing sleep transition and show progress in chat/actionbar ("X/Y players sleeping"). `100` = everyone.

- [x] **#21 World border option**
  - Target: options e.g. `world-border-size` (full width in blocks; `0`/unset = disabled, default disabled) and `world-border-center-x` / `world-border-center-z` (default spawn or 0,0). Enforce on the server: players can't move outside (set back + message), can't place/break blocks outside, mobs don't spawn/walk outside, world generation needn't go past it. Sync the border to clients so prediction doesn't rubber-band. A translucent wall near the border is optional — only if cheap in both renderers.

- [ ] **#22 Configurable nametag distance with fade**
  - Target: option `nametag-distance` (blocks, default **100**, `0` disables nametags). Nametags fade smoothly with distance (alpha based, like Minecraft) rather than popping. The server sends the value to clients. Respect #19 (no nametags through portals).

- [ ] **#23 Toggleable health bar under player nametags** — Depends on: #22
  - Target: option `show-player-health` (default `false`). When enabled, remote players' nametags show a small health bar below the name, with the same distance and fade as #22. Replicate health to observers only when it changes.

---

## E. Visual, audio & feel polish

- [ ] **#24 Very fast looping sounds are way too loud**
  - Target: in the audio mixer (`src/features/audio/`) rate-limit per sound id: a minimum interval between plays of the same sound and/or a maximum number of simultaneous voices per sound id, plus a global safety limit on the summed gain of near-identical overlapping voices. Cases: many mobs, rapid block breaking, item pickup spam. Thresholds are constants; single normal sounds must not get quieter.

- [ ] **#25 Furnace and chest UIs still use old colored icons instead of the new 3D block models**
  - Target: all item/block icons in every container UI (furnace, chest, crafting table, inventory, creative picker, trading, hotbar) use the same new 3D/isometric item renderer. Find the legacy flat-color icon path and remove or redirect it so one icon pipeline remains.

- [ ] **#26 Smooth the time of day (sun/moon jump every second)**
  - Target: sun, moon, sky color and ambient light are driven by a continuously interpolated time value, not by the once-per-second world time. On clients advance time locally every frame at the game's time rate and gently correct toward the server value on sync packets; snap only on large jumps (sleeping, `/time set`).

- [ ] **#27 Entities aren't lit like blocks — add a graphics toggle**
  - Target: entities (mobs, players, dropped items…) use the light level (sky + block light) at their position, matching block lighting and the day/night brightness curve. Add a graphics setting ("Entity lighting"), **enabled by default**, persisted, localized (en/pl). Implement in both renderers; when disabled, entities render as today. Sample light per entity (not per vertex) and smooth it over a few frames to avoid flicker at block boundaries.

- [ ] **#28 Doors are full blocks instead of thin**
  - Target: doors have a thin collision box, hitbox (raycast/outline) and mesh (~3/16 of a block thick), on the hinge side according to facing and open/closed state, for both halves. Update mesher, physics AABB, raycasting and selection outline; keep village-generated doors and saved data working.

- [ ] **#29 Slightly smoother stair step-up/down**
  - Target: when stepping up or down a stair/slab, smooth only the *camera* height over a few frames so it's less jerky — "lightly", not floaty. Collision stays exact and server-authoritative; no extra input lag; no smoothing for real jumps/falls.

- [ ] **#30 Leather item renders as a 3D planks model**
  - Target: the `Leather` item renders as a flat item sprite with a proper leather icon in inventory, hotbar, hand and as a dropped item. Check the texture index mapping; leather armor pieces must be unaffected.

- [ ] **#31 Furnace border too similar to stone**
  - Target: darker outline/border on the furnace texture (front and lit variant) so it is clearly distinguishable from stone. Keep lit/unlit consistent; verify in both renderers.

- [ ] **#32 Eating effects (local and remote players)** — Depends on: #24
  - Target: while eating, play a periodic chewing sound and spawn small crumb particles (textured from the food item) near the mouth; finish with an eat-complete sound if one exists. Replicate to other players (lightweight "eating" state + item type; observers produce sound and particles locally with 3D attenuation). Obey the sound rate limits from #24.

---

## F. Content & minor features

- [ ] **#33 Diamonds generate too high**
  - Target: diamond ore generates around the constant lava level and below (use the generator's lava-level constant as the upper bound; most veins just below it, none in the upper half of the world). Other ores unchanged. Existing worlds are not retroactively changed.

- [ ] **#34 Spawn-protected area overlay on the map is hidden by default**
  - Target: the map/minimap overlay of the spawn protected area defaults to **visible**. Explicitly saved settings are kept; only the default changes.

- [ ] **#35 `C` key → OptiFine-style zoom instead of sneak**
  - Target: remove `C` as a sneak alias (sneak stays on Left Shift). Holding `C` zooms: smooth FOV change (ease in/out), mouse sensitivity reduced proportionally, mouse wheel adjusts zoom while held, smooth return on release. Rebindable "Zoom" control; update README. Gamepad/touch controls unaffected.

- [ ] **#36 Achievement "Arachnophobia"**
  - Target: new achievement unlocked when the player kills their first spider (server-authoritative, works in multiplayer, persists in saves). Add toast, achievement list entry, icon and `en`/`pl` strings (suggested PL name: "Arachnofobia").

---

## Discovered issues

*(Agents: add one line per unrelated problem you find, with file path. Do not fix them in this pass.)*

-
