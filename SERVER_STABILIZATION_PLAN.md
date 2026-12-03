# RustCraft Server Stabilization & Authoritative Replication Plan

> **File Location:** `SERVER_STABILIZATION_PLAN.md` (committed at repository root)  
> **Overall Status:** `DONE (Phases 0–8 complete)`  
> **Target Audience:** AI Worker Agents (follow every instruction literally, one phase at a time)

---

## Mandatory Rules for Worker Models (READ THIS FIRST)

1. **Read Status First:** At the start of every session, read this entire file, check the **Phase Status Table**, and read the **Progress Log** at the bottom so you know exactly where the previous worker stopped.
2. **One Phase Per Commit:** Implement **ONE phase at a time** in strict numerical order (`Phase 0` -> `Phase 1` -> `Phase 2A` -> `Phase 2B` -> `Phase 3` -> `Phase 4` -> `Phase 5` -> `Phase 6A` -> `Phase 6B` -> `Phase 7` -> `Phase 8`). NEVER combine two phases into one commit.
3. **Update This File As You Work:**
   - When starting a phase: change its status in the **Phase Status Table** from `PENDING` to `IN PROGRESS`, and change the active checklist item from `[ ]` to `[~]`.
   - When finishing a checklist item: change `[~]` / `[ ]` to `[x]` immediately.
   - When finishing the whole phase: change its status to `DONE`, put the commit hash (or `(pending commit)` right before committing, then update or include in commit) in the table, and append an entry to the **Progress Log** with date, commit/summary, modified files, and test output.
4. **Platform Isolation (`AGENTS.md` Rule #2):** NEVER put `#[cfg(...)]` or `cfg!(...)` inside `src/features/` or `src/core/`. All OS/console/WASM/GPU branching belongs exclusively in `src/platform/`.
5. **File Size Limit (`AGENTS.md` Rule #3):** Keep every new or refactored `.rs` file between **150–350 LOC** (hard split above 400–450 LOC). Export narrow public facades in `mod.rs`.
6. **Never Run `cargo run`:** Running `cargo run` launches an interactive window and blocks forever. Only use `cargo check`, `cargo test`, or `cargo build`.
7. **Verify Before Every Commit:** Run ALL verification commands listed in the current phase. Do NOT commit if any `cargo check` or `cargo test` fails.
8. **Update `AGENTS.md`:** Whenever you create, delete, rename, or split files in `src/`, update Section 5 (`Living src/ Directory Map`) of `AGENTS.md` in the same commit.
9. **Do Not Invent Shortcuts:** Follow the exact struct names, field names, packet fields, and tests specified in each phase. If a phase says "DO NOT", obey it strictly.

---

## Phase Status Table

| Phase | Scope | Status | Commit |
|---|---|---|---|
| **Phase 0** | Immediate Network Latency, TCP Flush & Tick-Loop I/O Fixes | `DONE` | `be75fc5` |
| **Phase 1** | Generic Authoritative Replication Helper (`src/features/server/replication.rs`) | `DONE` | `505678a` |
| **Phase 2A** | Move `movement_auth` & Packet Dispatch into `ServerCore`, Slim `client_io.rs` (<= 350 LOC) | `DONE` | `ec6f21a` |
| **Phase 2B** | Align `LocalServerSession` (20 Hz) & Unify Client `apply_server_packet` | `DONE` | `aeb96e9` |
| **Phase 3** | Protocol v8 (Sequence/Revision IDs, Block Meta, Remove Legacy Split-Authority Packets) | `DONE` | `1df7908` |
| **Phase 4** | Fix Movement Validation, Crouch AABB, Gravity/Knockback & Teleport Ack Loop | `DONE` | `bc6e182` |
| **Phase 5** | Fix All 6 Chest & Container Item-Loss Root Causes + Persistence | `DONE` | `3e04ccd` |
| **Phase 6A** | Chunk `fluid_meta` Storage, Wire/Disk Sync & Mesher Support | `DONE` | `cc67f62` |
| **Phase 6B** | Authoritative Scheduled Fluid Simulation (`src/features/server/sim_fluids.rs`) | `DONE` | `9b446cd` |
| **Phase 7** | Client Cleanup, Full Regression Suite & Cross-Target Verification | `DONE` | `203c635` |
| **Phase 8** | Offload Chunk Disk Load & `flate2` Compression to Background Workers (Tick-Thread Hardening) | `DONE` | `(pending commit)` |

---

## 1. Root Cause Analysis — Why the Server Is Currently Broken

### 1.1 Desyncs, Lag & Player Rubber-Banding ("Pulling Player Back")

1. **Server speed limits are strictly narrower than client physics:**
   - **Locations:** `src/features/net/server/client_io.rs:952-979` vs `src/features/physics/constants.rs:4-13` and `src/app/gameplay/movement.rs:278-305, 418-458`.
   - Client `SPRINT_SPEED = 8.5` m/s and sprint-jumping adds `SPRINT_JUMP_BOOST = 1.8` (**10.3 m/s** horizontal), but server caps `horizontal_speed` at `8.0` m/s.
   - Client sprint-flying is `FLY_SPEED * 2.0 = 24.0` m/s, but server caps fly at `18.0` m/s.
   - Server checks falling using `vertical_distance = displacement.y.abs()` against the `8.0` m/s upward limit and a hard-capped `1.0` block budget (`horizontal_budget.min(1.0)`, `vertical_budget.min(1.0)`), while client falls under `GRAVITY = 22.0` up to `TERMINAL_VELOCITY = 50.0` m/s. After just ~0.36 s (~1.5 blocks) of falling, the client exceeds `8.0` m/s and gets rubber-banded mid-air.
   - Server emits knockback in `PlayerHurt` (`src/features/server/player_state.rs:215-221`) where the client adds `knockback * 8.0` horizontally and `vertical_velocity = 3.5` (`src/app/gameplay/net_sync.rs:203-205`), without granting any movement budget credit on the server.
   - The `.min(1.0)` budget cap rejects any legal movement after a >125 ms network hiccup.

2. **Wall-clock `elapsed` breaks under TCP coalescing:**
   - **Location:** `src/features/net/server/client_io.rs:957, 1038`.
   - Server computes `let elapsed = client.last_move_at.elapsed().as_secs_f32().min(1.0);` and resets `client.last_move_at = Instant::now();` on every accepted packet.
   - When 2 or more `PlayerMove` packets arrive in the same 50 ms tick (normal TCP batching), packet #1 consumes the `1.0`-capped budget and resets `last_move_at`. Packet #2 runs microseconds later with `elapsed ≈ 0.0`, receives almost zero budget, and is immediately rejected -> `Teleport`!

3. **No Teleport Sequence ID / Ack -> self-sustaining rubber-band feedback loop:**
   - **Locations:** `src/features/net/protocol/types.rs:35-45, 219-224`, `src/features/net/server/client_io.rs:1167-1186`, `src/app/gameplay/net_sync.rs:426-435`, `src/app/session_bridge.rs:162-171`.
   - `ServerPacket::Teleport { x, y, z, dimension }` has no `teleport_id`, and `ClientPacket::PlayerMove` has no `last_teleport_id`.
   - `correct_movement()` zeroes `horizontal_move_budget = 0.0` and `vertical_move_budget = 0.0` and emits `Teleport`.
   - While `Teleport` is in flight, the client keeps sending `PlayerMove` from its old position every 50 ms. When those in-flight packets arrive at the server, they fail the displacement check against the corrected position with `budget == 0.0`, triggering another `correct_movement()`, another `Teleport`, and another budget zeroing in a loop.
   - On receiving `Teleport`, the client never resets `vertical_velocity`, `horiz_velocity`, or `fly_velocity`, so the player immediately keeps flying/falling from the corrected spot.

4. **Noclip AABB check ignores crouching:**
   - **Locations:** `src/features/server/core.rs:488-503`, `src/features/net/server/client_io.rs:980`, `src/app/gameplay/movement.rs:187-204`, `src/features/physics/constants.rs:16-19`.
   - Client lowers eye height from `STANDING_EYE_OFFSET = 1.62` to `CROUCH_EYE_OFFSET = 1.27` (smoothly lerped).
   - Server `player_position_collides` always subtracts `STANDING_EYE_OFFSET` (`1.62`), placing the AABB bottom `0.35` blocks INSIDE the solid floor whenever the player crouches -> instant collision rejection and rubber-band.

5. **Anti-fly hover timer false positives:**
   - **Locations:** `src/features/net/server/client_io.rs:985-1031`, `src/features/physics/aabb.rs:37-51`, `src/app/gameplay/movement.rs:336-337`, `src/features/server/world_store.rs:242-250`.
   - Ground support checks only the single center point `(x, feet - 0.06, z)` instead of the full `±PLAYER_HALF_WIDTH` (`0.3`) AABB. Standing or sneaking on a block edge sets `supported = false` and teleports the player back after 1.5 s.
   - Ladder detection checks only center points instead of AABB overlap (`player_touches_ladder`).
   - `Kelp` and `Seagrass` are missing from `in_safe_medium`, even though client physics treats them as water.
   - Unloaded server chunks return `BlockId::Air` from `ServerWorld::get_block`, so walking into an unloaded chunk triggers the 1.5 s hover kickback.

6. **Artificial network latency, missing flush, and tick-thread disk stalls:**
   - **No end-of-tick TCP flush (`src/features/net/server/config.rs:56-71`, `src/features/net/server/runner.rs:454-538`):** `ConnectedClient::send_packet()` only pushes bytes into `tx_buffer`; `runner.rs` sleeps at the end of the tick without calling `flush_outgoing()`. Outgoing packets wait until the next tick's `read_client_packets()`, adding **+50 ms** forced latency to every packet.
   - **Missing `TCP_NODELAY` (`src/features/net/server/runner.rs:301-320`):** Accepted client sockets call `set_nonblocking(true)` but never `set_nodelay(true)`, leaving Nagle's algorithm enabled (+40–200 ms delayed-ACK stalls).
   - **Single 4096-byte `read()` per tick (`src/features/net/server/client_io.rs:96-103`):** Server reads at most 4 KB per client per tick instead of looping until `WouldBlock`, stalling bursts across multiple ticks.
   - **Synchronous disk I/O on the single server tick thread:** Client sends `ClientPacket::PlayerData` every 1.0 s (`src/app/gameplay/net_sync.rs:515-520`), and server executes synchronous `std::fs::write` on `playerdata/*.dat` inside `read_client_packets` (`client_io.rs:697-708`). On autosave, `ServerCore::tick` calls `self.save_world()` synchronously (`core.rs:251`) AND emits `RequestSaveAll`, causing `dispatch_core_outgoing` (`dispatch.rs:66`) to call `core.save_world()` a **second** time synchronously!
   - **Remote player stutter (`src/features/net/client/recv.rs:21-37, 143-186`, `client_io.rs:1065`):** `RemotePlayer` `yaw`/`pitch` snap without interpolation, and `client_io.rs` pushes duplicate `PlayerPosUpdate` entries into the same `PlayerPositions` packet when multiple `PlayerMove` packets arrive in one tick.

### 1.2 Items Randomly Disappearing After Re-Opening a Chest (6 Confirmed Causes)

1. **`ContainerSync` / `InventorySync` are never applied while `GameState::Chest` is open + empty `thin_world.chests` in SP + unconditional overwrite on close:**
   - **Locations:** `src/app/frame.rs:238-258`, `src/app/gameplay/mod.rs:65`, `src/app/gameplay/net_sync.rs:467-495`, `src/features/server/local_session.rs:135-146`, `src/app/gameplay/world_interact.rs:280-288`, `src/app/containers/chest_furnace.rs:106-116`, `src/features/server/inventory_containers.rs:166-198`.
   - `frame.rs:238` buffers MP events into `pending_network_events` whenever `state != Playing`; `local_session.tick()` only runs in `GameState::Playing`.
   - `LocalServerSession::from_world` builds `thin_world = World::new_client(active_dim)` without copying chests/furnaces.
   - Opening a chest sends `InteractBlock`, the server replies with `ContainerSync`, **and the client never drains or applies it while `GameState::Chest` is open**.
   - **In Survival:** Any click sends `ContainerAction` built from the stale/empty local chest -> server `before != after` conservation rejects it -> resync packets sit unapplied -> closing applies the delayed `ContainerSync` -> items disappear on re-open.
   - **In Creative:** Simply closing the chest unconditionally sends `ContainerAction` (`chest_furnace.rs:116`) with the stale/empty local chest. Because `is_survival == false`, the server skips conservation and **permanently overwrites `sim.chests` with empty slots**.

2. **Client slot/shift-click operations lose tool durability and illegally stack damageable items:**
   - **Locations:** `src/app/containers/chest_furnace.rs:24-28, 170-176`, `src/features/world/tile_entity.rs:170-194`, `src/features/player/inventory/ops.rs:101-131, 202-208`, `src/features/server/inventory_auth.rs:33-38, 159-160`.
   - `ChestData::add_item`, `Inventory::add_item`, and `handle_slot_right_click` construct `ItemStack::new(...)`, resetting durability to max; `handle_slot_left_click` stacks identical tools/armor to `count = 2`.
   - Server `multiset_signature` keys damageables by `(block, durability)` and `stack_from_net` clamps damageable `count` to `1`. Result: Survival silently rejects the move (items vanish on re-open); Creative permanently deletes the second stacked tool.

3. **No chest/furnace persistence on dedicated servers or LAN hosting:**
   - **Locations:** `src/features/server/persistence.rs`, `src/features/server/core.rs:167-240`, `src/features/net/server/runner.rs:27-33, 206-219`, `src/features/world/codec.rs:49-52`.
   - `WorldPersistence::Directory` never saves or loads `sim.chests` or `sim.furnaces`; `EmbeddedServerState` omits them when hosting LAN. Server restarts and LAN transitions wipe all chests. (Also `world/codec.rs:49-52` omits durability in SP `RUSTCRAFT9` chest serialization.)

4. **Client generates fake village loot on uninitialized chests:**
   - **Locations:** `src/features/world/blocks_access.rs:21-30` vs `src/features/server/sim_interact.rs:178-182`.
   - Client `World::get_or_create_chest` generates `generate_blacksmith_loot` / `generate_house_loot` when missing from local cache, while server inserts `ChestData::new()` (empty). Client and server instantly disagree -> conservation failure -> item loss.

5. **Unsequenced `ContainerSync` echoes overwrite newer optimistic client edits:**
   - **Locations:** `src/features/server/inventory_containers.rs:199-207`, `src/app/gameplay/net_sync_events.rs:88-96`.
   - Server broadcasts `ContainerSync` to everyone with no sequence/revision number; client `apply_container_sync` unconditionally overwrites `self.world.chests`. Under latency, Click 1's echo arrives after Click 2 and rolls back the chest, corrupting Click 3.

6. **Orphaned cursor item (`held_item`) on full-inventory close + crafting desync:**
   - **Locations:** `src/app/containers/chest_furnace.rs:109-115`, `src/features/net/protocol/entries.rs:62-82`, `src/features/world/codec.rs:75-84`, `src/features/server/inventory_auth.rs:304-329`, `src/app/containers/inventory.rs:715-759`, `src/features/server/inventory_containers.rs:88-108`.
   - Remainder in `held_item` when closing a chest with a full inventory is never saved in `PlayerData` / `SavedPlayerData` and is lost on disconnect/save.
   - Client crafting puts the output into `held_item` (cursor) while server `handle_craft_recipe` puts it into `hotbar`/`main` and does not emit `InventorySync` unless overflow occurs.

### 1.3 Liquids Spreading Without Levels

1. **Protocol carries no fluid level:**
   - **Locations:** `src/features/net/protocol/types.rs:201-207`, `src/features/server/portals.rs:273-298`.
   - Commit `f9bdef2` only tracked levels in a server-only `HashMap` (`ServerSimulation.fluid_levels`). `ServerPacket::BlockChange`, `ChunkData`, and `LocalChunkArc` transmit only `block: u8` and `biomes`.
2. **Client forces every network fluid block to level `8` (source / full cube):**
   - **Locations:** `src/features/world/blocks_access.rs:198, 240-265`.
   - `set_network_block` calls `set_block_inner`, which executes `set_fluid_level(pos, 8)` for any `Water` or `Lava`. Every flowing block renders as a full cube.
3. **Server fluid levels are not persisted:**
   - **Locations:** `src/features/server/persistence.rs`, `src/features/server/world_store.rs`, `src/features/server/sim_blocks.rs:291, 336`.
   - After server restart or chunk reload, `unwrap_or(8)` treats every flowing block as level `8` (source).
4. **Broken falling-fluid logic:**
   - **Locations:** `src/features/server/sim_blocks.rs:295, 320, 337`.
   - Falling water copies parent level `8` all the way down (creating permanent infinite sources that never drain when the top source is removed), while falling water with level `< 8` fails the strict `> level` upper-neighbor check and flickers/punches holes every tick.
5. **Wrong decay steps and flow rules:**
   - **Locations:** `src/features/server/sim_blocks.rs:299-308, 353`.
   - Water uses decay step `2` (3 blocks instead of 7), lava uses `4` (1 block instead of 3), existing lower-level flowing cells are never upgraded to higher levels, there is no 2-source infinite water rule, and first-come spawn order lets weaker streams overwrite stronger ones.
6. **Player-radius scanning:**
   - **Locations:** `src/features/server/sim_blocks.rs:268-270`, `src/features/server/simulation.rs:121-123`.
   - Fluids only tick inside `±8` horizontal / `-10..+8` vertical around living players every `0.25` s; flow freezes outside that box and double-ticks when players overlap.

### 1.4 Authority Chaos, Duplicated Paths & Replication Boilerplate

1. **Zero sequence or revision numbers** on any state packet in `src/features/net/protocol/types.rs` (only `Ping`/`Pong` carry `seq: u32`).
2. **`client_io.rs` is 1,615 LOC** (4× the `AGENTS.md` 400 LOC limit) and duplicates game logic:
   - Shadowed state in `ConnectedClient` (`x, y, z, yaw, pitch, dimension, player_data`) synced manually across 6 places.
   - 280 lines of movement/portal validation (`validate_player_move`, `correct_movement`, `find_portal_translation`).
   - Handshake bed-respawn validation (`client_io.rs:220-250`) and 13-packet initial sync (`318-395`).
   - `/auth` mutating `ServerCore` directly (`500-557`), `SpawnMob` reading stale `client.player_data` (`637-640`), PvP gating (`600-619`).
3. **8 behavioral divergences between SP (`LocalServerSession`) and TCP (`client_io.rs`/`net_sync.rs`):**
   - SP bypasses `validate_player_move`, accepts client `PlayerDeath`, passes client `AttackMob` damage, passes `None` for `SpawnMob` held block, omits `PlayerVitalsSync`/`PlayerPermissions`/`LoginSuccess` on join, ticks with variable frame `dt` instead of fixed `0.05` s, duplicates `allow_pickup`, and duplicates a 218-line packet `match` in `src/app/session_bridge.rs:125-343` (which forgets `out.request_release_mouse = true` on death!).
4. **Massive replication boilerplate (non-test server code):**
   - `emit_inventory_sync`: **31** occurrences (30 call sites + 1 helper).
   - `broadcast_dim_block_change`: **31** occurrences (+ 1 inline duplicate in `chunk_stream.rs:216-232`).
   - Direct `emit(ServerOutgoing::...)`: **62** calls.
   - `emit_world_event`: **16** occurrences.
   - `send_vitals` / `PlayerVitalsSync`: **9** places.
   - `ContainerSync`: **7** manual builds, **broadcasting to ALL players globally regardless of dimension or loaded chunks**.
   - `WeatherSync` (**6**), `TimeSync` (**5**), `send_permissions` (**5**), `GrantItem` (**3** overlapping inventory path).
5. **Client optimistic logic fighting server authority:**
   - Periodic `ClientPacket::PlayerData` every 1.0 s (`net_sync.rs:515-520`) fights in-flight server pickups/durability/crafts via `apply_client_inventory_layout`, causing inventory slot rubber-banding.
   - `mining.rs:78-124, 215-250` runs local combat damage, local durability loss, and full local block-break before server confirmation, then truncates `self.items` as a workaround.
   - `vitals.rs:157-177` runs player-pushing unconditionally before the `has_server_session()` early return.

---

## 2. Target Architecture — Generic Authoritative Replication Helper

```mermaid
flowchart TB
    IN["Client Intent (PlayerMove, BlockChange, ContainerAction, CraftRecipe, Attack...)"]
    TR["Transport (Thin TCP Adapter OR LocalServerSession)"]
    PKT["ServerCore::handle_client_packet(player_id, ClientPacket)"]
    SIM["Authoritative Simulation + Replicated&lt;T&gt; + Dirty Flags"]
    HUB["ReplicationHub::flush_replication (once at end of ServerCore::tick)"]
    OUT["ServerOutgoing (chunk-scoped BlockChange/ContainerSync, rev-stamped InventorySync/Vitals)"]
    CLI["Single Client Handler: app.apply_server_packet(ServerPacket)"]

    IN --> TR --> PKT --> SIM --> HUB --> OUT --> CLI
```

### Concrete Rust Design for `src/features/server/replication.rs`

Workers MUST create `src/features/server/replication.rs` using this exact core design (pure Rust, zero external crates, zero `#[cfg]`):

```rust
use std::collections::{HashMap, HashSet};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::world::DimensionId;

/// Generic revision-tracked wrapper for authoritative server state.
#[derive(Clone, Debug)]
pub struct Replicated<T> {
    value: T,
    rev: u32,
}

impl<T> Replicated<T> {
    pub fn new(value: T) -> Self {
        Self { value, rev: 1 }
    }

    #[inline]
    pub fn get(&self) -> &T {
        &self.value
    }

    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        self.rev = self.rev.wrapping_add(1).max(1);
        &mut self.value
    }

    #[inline]
    pub fn set_if_changed(&mut self, next: T) -> bool
    where
        T: PartialEq,
    {
        if self.value != next {
            self.value = next;
            self.rev = self.rev.wrapping_add(1).max(1);
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn rev(&self) -> u32 {
        self.rev
    }
}

/// Per-player dirty flags flushed once at the end of ServerCore::tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerDirty(pub u32);

impl PlayerDirty {
    pub const INVENTORY: u32 = 1 << 0;
    pub const VITALS: u32 = 1 << 1;
    pub const PERMISSIONS: u32 = 1 << 2;
    pub const INITIAL_SYNC: u32 = 1 << 3;

    #[inline]
    pub fn mark(&mut self, flag: u32) {
        self.0 |= flag;
    }

    #[inline]
    pub fn take(&mut self, flag: u32) -> bool {
        let had = (self.0 & flag) != 0;
        self.0 &= !flag;
        had
    }
}

/// World-wide dirty flags flushed with optional cadence throttling.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorldDirty(pub u32);

impl WorldDirty {
    pub const TIME: u32 = 1 << 0;
    pub const WEATHER: u32 = 1 << 1;
    pub const MOBS: u32 = 1 << 2;
    pub const ITEMS: u32 = 1 << 3;
    pub const ARROWS: u32 = 1 << 4;
    pub const TNTS: u32 = 1 << 5;

    #[inline]
    pub fn mark(&mut self, flag: u32) {
        self.0 |= flag;
    }

    #[inline]
    pub fn take(&mut self, flag: u32) -> bool {
        let had = (self.0 & flag) != 0;
        self.0 &= !flag;
        had
    }
}

/// Central per-tick replication coalescer owned by ServerCore.
#[derive(Default)]
pub struct ReplicationHub {
    pub dirty_blocks: HashMap<(DimensionId, IVec3), (BlockId, u8)>,
    pub dirty_containers: HashSet<(DimensionId, IVec3)>,
    pub world_dirty: WorldDirty,
}

impl ReplicationHub {
    #[inline]
    pub fn mark_block(&mut self, dim: DimensionId, pos: IVec3, block: BlockId, meta: u8) {
        self.dirty_blocks.insert((dim, pos), (block, meta));
    }

    #[inline]
    pub fn mark_container(&mut self, dim: DimensionId, pos: IVec3) {
        self.dirty_containers.insert((dim, pos));
    }

    #[inline]
    pub fn mark_world(&mut self, flag: u32) {
        self.world_dirty.mark(flag);
    }
}
```

### Before vs. After Boilerplate Reduction

| Pattern | Before (Current Code) | After (`ReplicationHub`) |
|---|---|---|
| Inventory sync | 30 scattered `emit_inventory_sync(core, id)` calls | Mutate inventory + `player.mark_dirty(PlayerDirty::INVENTORY)` -> at most **1** rev-stamped `InventorySync` per player per tick |
| Vitals sync | 9 manual `send_vitals` / `PlayerVitalsSync` builds | `player.mark_dirty(PlayerDirty::VITALS)` -> at most **1** `PlayerVitalsSync` per player per tick |
| Permissions sync | 5 manual `send_permissions` calls | `player.mark_dirty(PlayerDirty::PERMISSIONS)` -> at most **1** `PlayerPermissions` per player per tick |
| Block changes | 31 `broadcast_dim_block_change` + 1 inline loop | `core.replication.mark_block(dim, pos, block, meta)` -> deduplicated per `(dim, pos)` and sent ONLY to players holding `(dim, cx, cz)` in `loaded_chunks` |
| Container updates | 7 manual global `Broadcast(ContainerSync)` to all players | `core.replication.mark_container(dim, pos)` -> deduplicated and sent ONLY to players who have `(dim, cx, cz)` loaded |
| Initial join sync | Duplicated 13-pkt block (`client_io.rs`) vs 8-pkt block (`local_session.rs`) | Single `ServerCore::on_player_join(...)` marks `PlayerDirty::INITIAL_SYNC` |

---

## 3. Detailed Phase-by-Phase Execution Plan (Phases 0–7)

---

### Phase 0: Immediate Network Latency, TCP Flush & Tick-Loop I/O Fixes

**Goal:** Eliminate artificial 50–200 ms TCP delays, single-read stalling, duplicate synchronous autosaves, and per-second synchronous `PlayerData` disk writes without changing the wire protocol yet.

**Files to Modify:**
- `src/features/net/server/runner.rs`
- `src/features/net/server/client_io.rs`
- `src/features/net/server/dispatch.rs`

**Checklist:**
- [x] **0.1 Enable `TCP_NODELAY` on accepted sockets (`runner.rs:301-320`):**
  - Right after `let _ = stream.set_nonblocking(true);`, call `let _ = stream.set_nodelay(true);` for both direct TCP accepts and relay connections.
- [x] **0.2 Flush all client `tx_buffer`s at the end of every tick (`runner.rs:454-538`):**
  - At the end of the tick loop (after `dispatch_core_outgoing`, `PlayerPositions`, `Ping`, `PlayerList`, and **before** `thread::sleep`), iterate over `clients` and call `client.flush_outgoing()`. Mark clients with fatal write errors (excluding `WouldBlock` / `Interrupted`) for disconnect using the existing disconnect helper.
- [x] **0.3 Drain TCP `read()` until `WouldBlock` (`client_io.rs:96-103`):**
  - Replace the single `client.stream.read(&mut buf)` call with a `loop` that reads up to a per-tick cap (e.g. `256 * 1024` bytes per client per tick) until `Err(e) if e.kind() == ErrorKind::WouldBlock`. Keep handling `Ok(0)` as remote disconnect and `ErrorKind::Interrupted` as retry.
- [x] **0.4 Deduplicate `PlayerPosUpdate` per player per tick (`client_io.rs` + `runner.rs`):**
  - When multiple `PlayerMove` packets from the same player are processed in one tick, keep only the **latest** `PlayerPosUpdate` per `player_id` (overwrite existing entry in `out.player_pos_updates` or use a `HashMap<u32, PlayerPosUpdate>`) before broadcasting `ServerPacket::PlayerPositions`.
- [x] **0.5 Fix duplicate synchronous `save_world()` on autosave (`dispatch.rs:65-86` vs `core.rs:249-253`):**
  - `ServerCore::tick()` already calls `let _ = self.save_world();` before emitting `ServerOutgoing::RequestSaveAll`. Remove the redundant `core.save_world()` call inside `dispatch_core_outgoing` (`ServerOutgoing::RequestSaveAll` arm) so `dispatch.rs` only saves `playerdata/*.dat` for connected players.
- [x] **0.6 Stop synchronous disk writes on every 1.0 s `PlayerData` packet (`client_io.rs:681-709`):**
  - When receiving `ClientPacket::PlayerData`, update in-memory `client.player_data` (after `apply_client_inventory_layout`), but **DO NOT** call `save_player_data(...)` synchronously on every packet. Rely on autosave (`RequestSaveAll`) and player disconnect save (`runner.rs`) to write `playerdata/*.dat`.

**Pitfalls to Avoid:**
- Do NOT break HTTP health check handling (`GET ` / `HEAD `) in `client_io.rs:104-137` when looping `read()`. Read into `client.rx_buffer` in the drain loop first, then check HTTP health or `extract_packets(&mut client.rx_buffer)`.
- Do NOT change `PROTOCOL_VERSION` in Phase 0.

**Tests to Add:**
- In `src/features/net/server/tests_a.rs` (or `tests_c.rs`):
  - `tcp_nodelay_and_end_of_tick_flush_delivers_packet_same_tick`: Verify that after a tick emits a packet, the client socket receives it immediately without requiring a second tick.
  - `read_loop_drains_multiple_coalesced_packets_in_one_tick`: Send >4 KB (e.g., multiple packets totaling >8 KB) in one write and verify all packets are parsed in a single `read_client_packets` pass.

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
```

**Commit Message:** `perf(net-server): flush TCP at end of tick, enable TCP_NODELAY, drain reads, remove duplicate save`

---

### Phase 1: Generic Authoritative Replication Helper (`src/features/server/replication.rs`)

**Goal:** Eliminate the 100+ scattered manual packet-emit boilerplate sites by introducing `ReplicationHub`, `Replicated<T>`, `PlayerDirty`, and `WorldDirty`, flushed once at the end of `ServerCore::tick()`.

**Files to Create / Modify:**
- **Create:** `src/features/server/replication.rs` (150–350 LOC)
- **Modify:** `src/features/server/mod.rs`, `src/features/server/core.rs`, `src/features/server/inventory_auth.rs`, `src/features/server/inventory_containers.rs`, `src/features/server/inventory_actions.rs`, `src/features/server/inventory_use.rs`, `src/features/server/chunk_stream.rs`, `src/features/server/portals.rs`, `src/features/server/player_state.rs`, `src/features/server/simulation.rs`, `src/features/server/sim_blocks.rs`, `src/features/server/sim_interact.rs`, `src/features/server/entities.rs`, `src/features/server/entities_tick.rs`, `src/features/server/entities_arrows.rs`, `src/features/server/commands*.rs`, `AGENTS.md`

**Checklist:**
- [x] **1.1 Create `src/features/server/replication.rs`:**
  - Implement `Replicated<T>`, `PlayerDirty`, `WorldDirty`, and `ReplicationHub` as designed in Section 2.
  - Implement `pub(super) fn flush_replication(core: &mut ServerCore)` (or split helpers if >300 LOC):
    1. **Per-player dirty flush:** For each `player` in `core.players`:
       - If `dirty.take(PlayerDirty::PERMISSIONS)` -> emit `ToPlayer(id, ServerPacket::PlayerPermissions { ... })`.
       - If `dirty.take(PlayerDirty::VITALS)` -> emit `ToPlayer(id, ServerPacket::PlayerVitalsSync { ... })`.
       - If `dirty.take(PlayerDirty::INVENTORY)` -> increment `player.inv_rev` and emit `ToPlayer(id, ServerPacket::InventorySync { ... })`.
    2. **Chunk-scoped block flush:** Drain `core.replication.dirty_blocks`. For each `((dim, pos), (block, _meta))`, compute `chunk_key = (dim, pos.x >> 4, pos.z >> 4)`. Emit `ToPlayer(pid, ServerPacket::BlockChange { x, y, z, block: block.to_u8(), dimension: dim.to_u8() })` ONLY to players whose `loaded_chunks.contains(&chunk_key)`.
    3. **Chunk-scoped container flush:** Drain `core.replication.dirty_containers`. For each `(dim, pos)`, compute `chunk_key = (dim, pos.x >> 4, pos.z >> 4)`. Look up `core.sim.chests` or `core.sim.furnaces` (or build empty snapshot if removed) and emit `ContainerSync` ONLY to players whose `loaded_chunks.contains(&chunk_key)` (fixes global container broadcast bug!).
    4. **World snapshots:** Flush `TimeSync`, `WeatherSync`, `MobSnapshot`, `ItemSync`, `ArrowSync`, `TntSync` when their `WorldDirty` bits are set.
- [x] **1.2 Integrate into `ServerPlayer` and `ServerCore` (`core.rs`):**
  - Add `pub dirty: PlayerDirty`, `pub inv_rev: u32`, `pub vitals_rev: u32` to `ServerPlayer`.
  - Add `pub replication: ReplicationHub` to `ServerCore`.
  - Add convenience methods on `ServerCore`: `mark_player_dirty(&mut self, id: u32, flag: u32)`, `mark_block_dirty(&mut self, dim: DimensionId, pos: IVec3, block: BlockId, meta: u8)`, `mark_container_dirty(&mut self, dim: DimensionId, pos: IVec3)`.
  - Call `flush_replication(self);` at the very end of `ServerCore::tick(&mut self, dt: f32)` (after `tick_entities` and autosave).
  - IMPORTANT: Also provide `core.flush_replication_now()` for callers outside `tick()` (such as unit tests or immediate synchronous packet dispatch if needed) so existing tests calling handlers without `core.tick()` still see outgoing packets, OR ensure tests / `runner.rs` drain after `flush_replication`. **Check existing tests carefully!** If existing unit tests call `core.handle_block_change(...)` and immediately call `core.drain_outgoing()` without calling `core.tick()`, either call `flush_replication` in a test helper or keep a wrapper in `ServerCore` until tests call `core.tick(0.05)` / `core.flush_replication()`.
- [x] **1.3 Replace scattered emit calls across `src/features/server/`:**
  - Replace all 30 `emit_inventory_sync` calls with `mark_player_dirty(id, PlayerDirty::INVENTORY)` (or have `emit_inventory_sync` simply call `mark_player_dirty(id, PlayerDirty::INVENTORY)` during transition, then remove the redundant calls).
  - Replace all 31 `broadcast_dim_block_change` calls and the duplicate loop in `chunk_stream.rs:216-232` with `core.mark_block_dirty(dim, pos, block, 0)`.
  - Replace all 7 manual `ContainerSync` builds in `inventory_containers.rs`, `sim_interact.rs`, `simulation.rs` with `core.mark_container_dirty(dim, pos)` (except explicit error resyncs sent to a single rejecting player if needed immediately, or mark container dirty + player dirty).
  - Replace `send_vitals` and `send_permissions` bodies to mark `PlayerDirty::VITALS` / `PlayerDirty::PERMISSIONS`.
- [x] **1.4 Update `AGENTS.md`:** Add `replication.rs` under `src/features/server/` in Section 5.

**Pitfalls to Avoid:**
- **Existing unit tests!** Many tests in `inventory_tests.rs`, `entity_tests.rs`, `portal_tests.rs`, and `tests_a..d.rs` call `core.handle_*()` and immediately call `core.drain_outgoing()` without calling `core.tick()`. If `flush_replication` only runs in `tick()`, those tests will fail unless either (a) `drain_outgoing()` calls `flush_replication(self)` automatically before draining, OR (b) you update those tests. **Recommended safe pattern:** Call `flush_replication(self)` inside `ServerCore::tick()` AND at the top of `ServerCore::drain_outgoing(&mut self)`! Because `flush_replication` clears dirty flags, calling it in both places is idempotent, coalesces within a tick, and guarantees zero broken tests!
- Keep `src/features/server/replication.rs` under 350 LOC and free of `#[cfg]`.

**Tests to Add:**
- In `src/features/server/replication.rs` (`#[cfg(test)] mod tests`):
  - `coalesces_multiple_inventory_marks_into_one_packet_per_tick`: Mark inventory dirty 5 times in one tick -> `drain_outgoing()` emits exactly 1 `InventorySync`.
  - `block_and_container_dirty_only_sent_to_players_with_loaded_chunk`: Player A has chunk `(0, 0)` loaded, Player B does not -> `mark_block_dirty` and `mark_container_dirty` emit packets ONLY to Player A.
  - `replicated_wrapper_increments_rev_only_on_change`: `set_if_changed` with equal value keeps `rev` unchanged; different value increments `rev`.

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
```

**Commit Message:** `refactor(server): add ReplicationHub and consolidate dirty-flag state replication`

---

### Phase 2A: Move `movement_auth` & Packet Dispatch into `ServerCore`, Slim `client_io.rs` (<= 350 LOC)

**Goal:** Move all game logic out of `src/features/net/server/client_io.rs` (from 1,615 LOC down to <= 350 LOC) into `ServerCore`, and eliminate shadowed player state in `ConnectedClient`.

**Files to Create / Modify:**
- **Create:** `src/features/server/movement_auth.rs` (150–350 LOC)
- **Create:** `src/features/server/packet_dispatch.rs` (150–350 LOC) — if `core.rs` would exceed 400 LOC
- **Modify:** `src/features/server/mod.rs`, `src/features/server/core.rs`, `src/features/net/server/client_io.rs`, `src/features/net/server/config.rs`, `src/features/net/server/runner.rs`, `src/features/net/server/dispatch.rs`, `AGENTS.md`

**Checklist:**
- [x] **2A.1 Move movement validation & portal crossing into `src/features/server/movement_auth.rs`:**
  - Move `validate_player_move`, `find_portal_translation`, and `correct_movement` from `client_io.rs:905-1187` into `src/features/server/movement_auth.rs` operating on `ServerPlayer` (NOT `ConnectedClient`).
  - Move `last_move_sim_time` / `horizontal_move_budget` / `vertical_move_budget` / `last_safe_pos` / `airborne_secs` / `airborne_start_y` onto `ServerPlayer` using `f32`/`f64` tick-accumulated simulation time (`core.sim_time`).
  - **CRITICAL WASM RULE:** `std::time::Instant::now()` panics on `wasm32-unknown-unknown`! Track server simulation time as `core.sim_time: f64` incremented by `dt as f64` inside `ServerCore::tick(dt)`. Never use `std::time::Instant` inside `src/features/server/`.
- [x] **2A.2 Create `ServerCore::on_player_join(...)` and `ServerCore::handle_client_packet(player_id, ClientPacket)`:**
  - Move dead-player bed-respawn validation (`client_io.rs:220-250`), `/auth` handling (`client_io.rs:500-557`), `SpawnMob` held-block lookup (reading `player.held_block()`, NOT `client.player_data`!), PvP gating (`client_io.rs:600-619`), and initial 13-packet join sync (`client_io.rs:318-395`) into `ServerCore`.
- [x] **2A.3 Remove shadowed fields from `ConnectedClient` (`config.rs`, `client_io.rs`, `dispatch.rs`):**
  - Remove duplicated `x, y, z, yaw, pitch, is_sneaking, is_sprinting, dimension, last_safe_pos, airborne_since, horizontal_move_budget, vertical_move_budget` from `ConnectedClient`.
  - Keep `ConnectedClient` strictly as a transport struct: `id`, `addr`, `stream`, `rx_buffer`, `tx_buffer`, `authenticated`, `nickname`, `ping_ms`, `rate_limiter`, `handshake_started_at`.
  - Read player positions/data for `PlayerPositions`, `PlayerList`, and `save_player_data` directly from `core.players`.
- [x] **2A.4 Slim `client_io.rs` to <= 350 LOC and enforce queue discipline:**
  - After moving game logic to `ServerCore`, `client_io.rs` must only handle TCP framing, HTTP health check, rate limiting, handshake auth validation, and forwarding `ClientPacket` to `core.handle_client_packet`.
  - Never call `client.send_packet(...)` directly for gameplay packets that bypass `core.outgoing` (only `LoginDisconnect` / `Pong` / pre-auth errors may send directly before a player enters `ServerCore`).
- [x] **2A.5 Update `AGENTS.md`:** Add `movement_auth.rs` (and `packet_dispatch.rs` if created) and note the slimmed `client_io.rs`.

**Pitfalls to Avoid:**
- **WASM build breakage:** Do NOT put `std::time::Instant` in `src/features/server/movement_auth.rs`! Run the WASM `cargo check` command in this phase to verify.
- **Line count limit:** Check `wc -l src/features/net/server/client_io.rs` and `src/features/server/movement_auth.rs` — every file must be <= 400 LOC (aim for 150–350 LOC).

**Tests to Add:**
- `spawn_mob_uses_server_inventory_not_stale_player_data`: Verify `ServerCore::handle_client_packet` checks `ServerPlayer.held_block()`.
- `server_core_on_player_join_emits_full_initial_sync`: Verify `on_player_join` emits `PlayerVitalsSync`, `PlayerPermissions`, `InventorySync`, and world snapshots.

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
cargo check --target wasm32-unknown-unknown --lib
```

**Commit Message:** `refactor(server): move movement_auth and packet dispatch into ServerCore, slim client_io`

---

### Phase 2B: Align `LocalServerSession` (20 Hz) & Unify Client `apply_server_packet`

**Goal:** Make Singleplayer (`LocalServerSession`) execute the exact same `ServerCore::on_player_join`, `ServerCore::handle_client_packet`, 20 Hz tick cadence, and unified client packet applicator as Multiplayer.

**Files to Modify:**
- `src/features/server/local_session.rs`
- `src/app/gameplay/net_sync.rs`
- `src/app/session_bridge.rs`

**Checklist:**
- [x] **2B.1 Align `LocalServerSession` (`local_session.rs`) with TCP server:**
  - Add a fixed `0.05` s tick accumulator (`tick_accum: f32`) inside `LocalServerSession::tick(dt)` (cap `dt <= 0.25`, step `while tick_accum >= 0.05 { self.core.tick(0.05); tick_accum -= 0.05; }`) so SP and MP run at the exact same 20 TPS simulation cadence!
  - Route `LocalServerSession::from_world` initial sync through `core.on_player_join` and route `LocalServerSession::send_*` methods through `self.core.handle_client_packet(self.local_player_id, ...)` instead of bypassing validation.
  - Ensure `LocalServerSession` marks `is_local = true` so SP skips TCP-only `/auth` password checks while still exercising unified `ServerCore` logic.
- [x] **2B.2 Unify client `apply_server_packet` (`net_sync.rs` + `session_bridge.rs`):**
  - Merge the 285-line `match` in `net_sync.rs:80-366` and the 218-line duplicate `match` in `session_bridge.rs:125-343` into ONE shared method `RustCraftApp::apply_server_packet(&mut self, pkt: ServerPacket, out: &mut NetSyncOut)` (or `apply_network_event`).
  - Ensure `out.request_release_mouse = true` on death works in BOTH SP and MP (fixing the missing line in `session_bridge.rs:234-240`).

**Pitfalls to Avoid:**
- Do NOT break SP pause behavior (`GameState::Paused` still skips calling `local_session.tick(dt)` when no remote LAN players are connected).
- Do NOT let `tick_accum` spiral if `dt` is huge after a pause/minimize — always clamp `dt = dt.min(0.25)`.

**Tests to Add:**
- `local_session_and_tcp_produce_identical_join_packets`: Verify `LocalServerSession::from_world` emits `PlayerVitalsSync` and `PlayerPermissions` just like TCP join.
- `local_session_steps_at_fixed_20hz_cadence`: Verify `tick(0.12)` runs 2 fixed `0.05` s ticks and keeps `0.02` s remainder.

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
cargo check --target wasm32-unknown-unknown --lib
```

**Commit Message:** `refactor(session): align LocalServerSession at 20Hz and unify client apply_server_packet`

---

### Phase 3: Protocol v8 (Sequence/Revision IDs, Block Meta, Remove Legacy Split-Authority Packets)

**Goal:** Upgrade the binary protocol from `PROTOCOL_VERSION = 7` to `8` so every movement correction, inventory sync, container edit, and block/fluid change carries explicit versioning/metadata, and remove split-authority packets (`ClientPacket::PlayerData`, `ServerPacket::GrantItem`).

**Files to Modify:**
- `src/features/net/protocol/types.rs`
- `src/features/net/protocol/codec.rs`
- `src/features/net/protocol/entries.rs`
- `src/features/net/protocol/tests.rs`
- All callers constructing/matching the updated packets in `src/features/server/`, `src/features/net/`, and `src/app/`

**Checklist:**
- [x] **3.1 Bump `PROTOCOL_VERSION` from `7` to `8` (`types.rs:6`).**
- [x] **3.2 Add Teleport Ack IDs:**
  - `ServerPacket::Teleport { x: f32, y: f32, z: f32, dimension: u8, teleport_id: u32 }`
  - `ClientPacket::PlayerMove { x: f32, y: f32, z: f32, yaw: f32, pitch: f32, is_sneaking: bool, is_sprinting: bool, is_blocking: bool, dimension: u8, last_teleport_id: u32 }`
- [x] **3.3 Add Inventory & Container Revision IDs:**
  - `ServerPacket::InventorySync { rev: u32, inv: InventorySnapshot }`
  - `ServerPacket::ContainerSync { rev: u32, dimension: u8, kind: u8, x: i32, y: i32, z: i32, chest: Option<ChestSnapshot>, furnace: Option<FurnaceSnapshot> }`
  - `ClientPacket::ContainerAction { base_rev: u32, inv_rev: u32, dimension: u8, kind: u8, x: i32, y: i32, z: i32, inv: InventorySnapshot, chest: Option<ChestSnapshot>, furnace: Option<FurnaceSnapshot> }`
- [x] **3.4 Add `meta: u8` to `ServerPacket::BlockChange`:**
  - `ServerPacket::BlockChange { x: i32, y: i32, z: i32, block: u8, meta: u8, dimension: u8 }` (used in Phase 6 for fluid levels; pass `0` for non-fluid blocks).
- [x] **3.5 Remove split-authority packets:**
  - Remove periodic `ClientPacket::PlayerData` upload from `net_sync.rs:515-520` and `client/state.rs:351-362`.
  - If clients still need to rearrange inventory slots in Survival, replace `ClientPacket::PlayerData` inventory layout syncing with an explicit `ClientPacket::InventoryRearrange { base_rev: u32, inv: InventorySnapshot }` (verified by `apply_client_inventory_layout` + conservation + `base_rev`), OR keep `ClientPacket::PlayerData` strictly removed so `ServerCore` is the sole persistence owner. **Use `ClientPacket::InventoryRearrange { base_rev: u32, inv: InventorySnapshot }` so client drag-and-drop inventory sorting works cleanly without touching vitals/position/gamemode!**
  - Remove `ServerPacket::GrantItem`; replace all 3 call sites (`entities.rs:427`, `entities_arrows.rs:166`, `commands_admin.rs:185`) with mutating `ServerPlayer.inventory` directly + `mark_player_dirty(id, PlayerDirty::INVENTORY)`.
- [x] **3.6 Update `codec.rs` and `protocol/tests.rs`:**
  - Encode/decode all new fields in big-endian matching existing `wire.rs` conventions.
  - Update all roundtrip tests in `src/features/net/protocol/tests.rs`.

**Pitfalls to Avoid:**
- Make sure `codec.rs` writes AND reads the exact same field order for every modified variant.
- Do NOT change `ChunkData` format in Phase 3 yet (that belongs to Phase 6).

**Tests to Add:**
- Roundtrip encode/decode tests in `src/features/net/protocol/tests.rs` for `Teleport(teleport_id)`, `PlayerMove(last_teleport_id)`, `InventorySync(rev)`, `ContainerSync(rev)`, `ContainerAction(base_rev, inv_rev)`, `BlockChange(meta)`, and `InventoryRearrange`.

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
```

**Commit Message:** `feat(protocol): bump to v8 with teleport/inventory/container revisions and block meta`

---

### Phase 4: Fix Movement Validation, Crouch AABB, Gravity/Knockback & Teleport Ack Loop

**Goal:** Completely eliminate movement rubber-banding, mid-air falling kickbacks, crouch collisions, edge-sneaking hover kickbacks, knockback rejections, and remote-player rotation snapping.

**Files to Modify:**
- `src/features/server/movement_auth.rs`
- `src/features/server/core.rs`
- `src/features/server/player_state.rs`
- `src/features/net/client/state.rs`
- `src/features/net/client/recv.rs`
- `src/app/gameplay/net_sync.rs`
- `src/app/gameplay/movement.rs`

**Checklist:**
- [x] **4.1 Implement Teleport Sequence ID / Ack Loop Prevention:**
  - Add `pub next_teleport_id: u32`, `pub pending_teleport_id: Option<u32>`, `pub pending_teleport_since: f64`, and `pub last_move_sim_time: f64` to `ServerPlayer`.
  - When `correct_movement` (or portal/command `/tp` / respawn) sends `ServerPacket::Teleport { ..., teleport_id }`, set `player.pending_teleport_id = Some(teleport_id)` and `pending_teleport_since = core.sim_time`.
  - In `validate_player_move`, if `player.pending_teleport_id` is `Some(pending)`:
    - If `last_teleport_id != pending`: ignore this stale in-flight `PlayerMove` (do NOT call `correct_movement` again!). If `core.sim_time - pending_teleport_since > 2.0`, re-emit `Teleport` once and refresh `pending_teleport_since`.
    - If `last_teleport_id == pending`: clear `player.pending_teleport_id = None` and accept movement from the new baseline.
  - On client (`net_sync.rs` / `apply_server_packet` + `NetworkClient` / `LocalServerSession`): store `last_acknowledged_teleport_id`, attach it to every outgoing `PlayerMove`, and when applying `ServerPacket::Teleport`, **reset `self.vertical_velocity = 0.0`, `self.horiz_velocity = Vec3::zero()`, `self.fly_velocity = Vec3::zero()`**.
- [x] **4.2 Fix Speed, Gravity, Knockback & Budget Caps (`movement_auth.rs`):**
  - Match `src/features/physics/constants.rs` with network headroom:
    - Walking horizontal cap: `6.5` m/s (client `WALK_SPEED` + strafe margin)
    - Sprinting / Sprint-Jump horizontal cap: `12.0` m/s (`SPRINT_SPEED 8.5 + SPRINT_JUMP_BOOST 1.8 = 10.3` + margin)
    - Flying horizontal & vertical cap: `26.0` m/s (`FLY_SPEED 12.0 * 2.0 = 24.0` + margin)
    - Upward vertical cap (non-fly): `10.5` m/s + Jump Boost margin
    - **Separate downward vertical cap:** allow downward displacement up to `TERMINAL_VELOCITY` (`55.0` m/s)! Never compare downward falling speed against the upward jump limit.
  - **Credit bucket instead of per-packet `1.0` reset:**
    - Compute `dt` from `(core.sim_time - player.last_move_sim_time).clamp(0.05, 0.5)` ONLY once per server tick (or allow multiple packets in the same tick to share the accumulated tick credit without resetting to `0.0`).
    - Raise budget cap from `.min(1.0)` to `.min((speed * 0.5).max(2.5))` so normal 150–250 ms TCP jitter never overflows a single packet.
    - In `correct_movement`, **DO NOT zero** `horizontal_move_budget` and `vertical_move_budget` to `0.0` (give at least `1.5` baseline credit after teleport ack).
  - **Knockback credit:** When `apply_player_damage` (`player_state.rs`) or `ArrowHitPlayer` or explosion applies knockback, grant `+4.0` horizontal and `+2.0` vertical credit to that `ServerPlayer` (with a 1.0 s grace window).
- [x] **4.3 Fix Crouch-Aware Noclip AABB (`core.rs:488-503`, `movement_auth.rs`):**
  - Change `player_position_collides(&self, dimension: u8, position: Vec3, is_sneaking: bool)` so it checks the AABB with either `STANDING_EYE_OFFSET` (`1.62`) or `CROUCH_EYE_OFFSET` (`1.27`) (or when `is_sneaking` / mid-lerp, shrinks AABB height slightly by `0.05` epsilon and uses `CROUCH_EYE_OFFSET` if `is_sneaking`, and only rejects if **both** `STANDING_EYE_OFFSET` and `CROUCH_EYE_OFFSET` collide so smooth crouch-lerp frames never false-trigger!).
  - Update `tick_player_vitals` (`player_state.rs:358-367`) to also respect `p.is_sneaking` eye offset.
- [x] **4.4 Fix Anti-Fly Hover Timer False Positives (`movement_auth.rs`):**
  - Replace single-point `below.is_solid()` with full AABB support check: `box_collides_server_world(&core.world, target_dim, feet_min, feet_max)` where `feet_min.y = feet - 0.08`, `feet_max.y = feet + 0.01`, `±PLAYER_HALF_WIDTH`.
  - Use AABB ladder overlap (matching `physics/aabb.rs:37-51`) instead of center-point check.
  - Include `BlockId::Kelp` and `BlockId::Seagrass` in `in_safe_medium`.
  - **Unloaded chunk guard:** If `core.world.get_chunk(target_dim, pos.x >> 4, pos.z >> 4)` is `None`, pause the hover timer and skip `player_position_collides` (do not teleport players back for moving near an unloaded chunk edge).
- [x] **4.5 Smooth Remote Player Rotation Interpolation (`recv.rs:143-186`):**
  - Store `target_yaw` and `target_pitch` on `RemotePlayer` and interpolate yaw (shortest angle wrap `[-π, π]`) and pitch smoothly each frame instead of snapping.

**Pitfalls to Avoid:**
- Do NOT allow `last_teleport_id` to wrap or stay permanently stuck if a packet is lost — include the 2.0 s re-emit timeout in `pending_teleport_id`.
- Verify that deliberate cheats (teleporting 50 blocks, flying 40 m/s in Survival, walking straight through a 2-block-thick stone wall) are STILL caught and corrected by tests.

**Tests to Add:**
- In `src/features/net/server/tests_c.rs` / `tests_d.rs` and `src/features/server/movement_auth.rs`:
  - `sprint_jump_and_sprint_fly_are_not_rubberbanded`
  - `falling_at_terminal_velocity_is_not_rubberbanded`
  - `crouching_on_solid_ground_and_edges_does_not_trigger_noclip_or_hover`
  - `in_flight_moves_during_pending_teleport_do_not_loop`
  - `knockback_grants_movement_credit_without_rubberband`
  - `cheating_speed_fly_and_noclip_through_wall_still_rejected`

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
cargo check --target wasm32-unknown-unknown --lib
```

**Commit Message:** `fix(server): fix movement budgets, crouch AABB, gravity/knockback, hover checks, and teleport ack`

---

### Phase 5: Fix All 6 Chest & Container Item-Loss Root Causes + Persistence

**Goal:** Guarantee zero item loss in chests and furnaces across Singleplayer, LAN Host, and Dedicated Server (both Survival and Creative).

**Files to Modify:**
- `src/app/frame.rs`
- `src/app/gameplay/net_sync.rs`
- `src/app/gameplay/world_interact.rs`
- `src/app/containers/chest_furnace.rs`
- `src/app/containers/inventory.rs`
- `src/features/world/tile_entity.rs`
- `src/features/world/blocks_access.rs`
- `src/features/world/codec.rs`
- `src/features/player/inventory/ops.rs`
- `src/features/server/local_session.rs`
- `src/features/server/local_session_save.rs`
- `src/features/server/inventory_containers.rs`
- `src/features/server/persistence.rs`
- `src/features/server/core.rs`
- `src/features/net/server/runner.rs`

**Checklist:**
- [x] **5.1 Apply `ContainerSync`, `InventorySync`, and `BlockChange` LIVE while `GameState::Chest` / `GameState::Furnace` / `GameState::Inventory` / `GameState::CraftingTable` are open:**
  - In `src/app/frame.rs:238-258`: when in container UI states (`Chest`, `Furnace`, `Inventory`, `CraftingTable`), still tick `local_session` (or drain pending `local_session` events) and drain `net_client.update(dt)`, then apply `ContainerSync`, `InventorySync`, `BlockChange`, `PlayerVitalsSync`, and `PlayerState` immediately via `apply_server_packet`!
  - Add `pub container_dirty: bool` and `pub container_rev: u32` / `pub inventory_rev: u32` on `RustCraftApp`.
  - When opening a chest/furnace (`world_interact.rs:280-288`), clear `container_dirty = false` and set `waiting_initial_container_sync = true` (in SP, drain `local_session.drain_pending()` immediately so the sync arrives in the very same frame!). Block UI slot clicks until the initial `ContainerSync` for that `(dim, pos)` has been received.
  - On closing chest/furnace (`chest_furnace.rs:106-116`): ONLY send `ContainerAction` if `container_dirty == true` (never send an unconditional overwrite on close!).
- [x] **5.2 Preserve tool durability & prevent damageable stacking on client:**
  - Add `ChestData::add_stack(&mut self, stack: ItemStack) -> u8` in `src/features/world/tile_entity.rs` that preserves `stack.durability` and NEVER stacks items where `stack.block.max_durability() > 0`.
  - Update `src/app/containers/chest_furnace.rs:24-28, 170-176` to use `add_stack` and `ItemStack::with_durability` instead of `add_item` / `ItemStack::new`.
  - In `src/features/player/inventory/ops.rs`:
    - `handle_slot_left_click` (`101-109`): only stack when `s.block.max_durability() == 0`; otherwise swap.
    - `handle_slot_right_click` (`123, 131`) and right-drag: preserve `durability` with `ItemStack::with_durability`.
    - Add/use `Inventory::add_stack` instead of `Inventory::add_item` whenever moving existing `ItemStack`s.
- [x] **5.3 Add dedicated-server & LAN container persistence + SP durability:**
  - In `src/features/server/persistence.rs`: implement `save_containers(&self, chests: &HashMap<(DimensionId, IVec3), ChestData>, furnaces: &HashMap<(DimensionId, IVec3), FurnaceData>)` and `load_containers(&self)` writing atomically to `world/containers.dat` (`RCCNT1` magic header, dimension `u8`, `(x, y, z)`, 27 chest slots `[block: u8, count: u8, durability: u16]`, furnace slots + burn/cook timers).
  - Load in `ServerCore::new` (`core.rs:182-189`) and save in `ServerCore::save_world` (`core.rs:229-240`) alongside dirty chunks/portals.
  - Add `chests` and `furnaces` transfer to `EmbeddedServerState` (`runner.rs:27-33, 206-219`) so opening a SP world to LAN preserves all chests and furnaces.
  - Fix `src/features/world/codec.rs:49-52` (SP `RUSTCRAFT9` format — bump or preserve backward compat with optional durability tail / new version `RUSTCRAFT10` keeping `RUSTCRAFT9` reader working!) so SP chest saves preserve tool durability.
- [x] **5.4 Disable fake client loot generation when `is_remote_world`:**
  - In `src/features/world/blocks_access.rs:21-30`: when `self.is_remote_world` is `true`, `get_or_create_chest` must insert `ChestData::new()` (empty) and NEVER call `generate_blacksmith_loot` or `generate_house_loot`. Move/ensure village loot generation runs on `ServerCore` world generation / first-open if applicable.
- [x] **5.5 Revision guard on `ContainerAction` / `ContainerSync`:**
  - Server stores `container_revs: HashMap<(DimensionId, IVec3), u32>` (incremented on every chest/furnace edit or furnace tick).
  - When `apply_container_sync` runs on the client, ignore stale `ContainerSync` echoes older than the latest unacknowledged `ContainerAction` sent by this client, EXCEPT when the packet is a server rejection/forced resync (`rev > client_known_rev` after rejection). Better yet: track `pending_container_edits: u32` or send `base_rev` in `ContainerAction`; if server rejects stale `base_rev`, emit `ContainerSync` + `InventorySync` directly to that player.
- [x] **5.6 Fix orphaned `held_item` on chest close + crafting sync:**
  - In `chest_furnace.rs:109-115`: on close, if `player.inventory.add_stack(held)` leaves a remainder `rem > 0`, try `chest.add_stack(rem_stack)` first (marking `container_dirty = true`); if STILL `rem > 0`, drop it into the world via `send_session_drop_item` so `player.inventory.held_item` is ALWAYS `None` upon returning to `GameState::Playing`.
  - In `src/features/server/inventory_containers.rs:88-108` (`handle_craft_recipe`): ALWAYS mark `PlayerDirty::INVENTORY` after a successful craft (not only on overflow), and align client crafting UI (`containers/inventory.rs:715-759`) with server result placement (or let server `InventorySync` reconcile cleanly).

**Pitfalls to Avoid:**
- **Backward Compatibility for SP saves:** Existing `RUSTCRAFT9` save files on disk MUST still load cleanly without crashing or losing existing chests! If adding durability to SP chest saves, read `RUSTCRAFT9` cleanly and only write `RUSTCRAFT10` on save.
- Do NOT skip testing Creative mode chest open -> close without edits -> re-open! That is a critical regression test.

**Tests to Add:**
- `chest_open_edit_close_reopen_preserves_items_survival_and_creative` (in `inventory_tests.rs` / `tests_d.rs`)
- `chest_damaged_tools_and_stacking_preserve_durability_without_loss`
- `dedicated_server_persists_and_reloads_chests_and_furnaces`
- `chest_close_with_full_inventory_returns_or_drops_cursor_item`
- `uninitialized_remote_chest_does_not_generate_fake_client_loot`

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
```

**Commit Message:** `fix(containers): eliminate chest item loss across SP/MP, preserve durability, persist containers`

---

### Phase 6A: Chunk `fluid_meta` Storage, Wire/Disk Sync & Mesher Support

**Goal:** Store fluid levels (`1..=8` + falling bit) directly on `Chunk`, transmit them over network/local `Arc` and disk persistence, and switch the client mesher to read `Chunk.fluid_meta` instead of forcing level `8`.

**Files to Modify:**
- `src/features/world/chunk.rs`, `src/features/world/blocks_access.rs`, `src/features/world/streaming.rs`, `src/features/world/dimension.rs`, `src/features/world/world_state.rs`
- `src/features/meshing/types.rs`, `src/features/meshing/cache.rs`, `src/features/meshing/emit.rs`, `src/features/meshing/culling.rs`
- `src/features/server/core.rs`, `src/features/server/world_store.rs`, `src/features/server/persistence.rs`, `src/features/server/chunk_stream.rs`, `src/features/server/local_session.rs`, `src/features/server/replication.rs`
- `src/app/gameplay/net_sync.rs`, `src/app/session_bridge.rs`

**Checklist:**
- [x] **6A.1 Store `fluid_meta` on `Chunk` (`src/features/world/chunk.rs`):**
  - Add `pub fluid_meta: Option<Arc<Vec<u8>>>` to `Chunk` (`16 * 64 * 16 = 16,384` bytes ONLY when a chunk contains non-source/flowing fluid! Keeping it `Option` avoids wasting RAM for all dry/source-only chunks on PS Vita's 180 MB heap).
  - Define exact bit encoding in `chunk.rs`:
    - `0`: default / source block (`level = 8`, `falling = false`)
    - Non-zero: `(level & 0x0F) | (if falling { 0x10 } else { 0 })` where `level` is `1..=8`.
  - Provide helper functions on `Chunk`: `get_fluid_meta(&self, lx, y, lz) -> u8`, `fluid_level_at(&self, lx, y, lz) -> u8` (returns `8` when `meta == 0`), `is_falling_fluid_at(&self, lx, y, lz) -> bool`, `set_fluid_meta(&mut self, lx, y, lz, meta: u8)` (using `Arc::make_mut` and lazily allocating `vec![0u8; CHUNK_VOLUME]` only when `meta != 0`).
- [x] **6A.2 Wire & Persistence Serialization (`chunk.rs`, `persistence.rs`, `chunk_stream.rs`, `local_session.rs`):**
  - Update `encode_chunk_payload` / `decode_chunk_payload` (`chunk.rs`) to include `has_fluid_meta: u8` + optional `16,384` bytes inside the `flate2`-compressed chunk payload. Keep `decode_chunk_payload` backward-compatible with payloads without `fluid_meta`, and bump `RCCHK1` -> `RCCHK2` in `persistence.rs` while keeping the `RCCHK1` fallback reader!
  - Update `ServerOutgoing::LocalChunkArc` (`core.rs`) and `LocalSessionEvent::ChunkArc` (`local_session.rs`) to carry `fluid_meta: Option<Arc<Vec<u8>>>`.
  - Update `ServerPacket::BlockChange` (`meta: u8`), `ReplicationHub::mark_block`, and `World::set_network_block_in_dimension` / `set_network_block_with_meta` (`blocks_access.rs`) so client writes the exact received `meta` instead of forcing level `8`!
- [x] **6A.3 Switch Client Mesher & World Access to `Chunk.fluid_meta`:**
  - Update `World::get_fluid_level` / `ChunkNeighborCache::fluid_level_at` (`meshing/cache.rs`) and `emit.rs` / `culling.rs` to read directly from `Chunk.fluid_meta` (or keep `fluid_levels` fallback ONLY until Phase 6B deletes it).
  - Render falling fluid (`is_falling == true`) at full vertical height (`1.0`) unless the block above is air and it's a top surface, matching standard voxel fluid visuals.

**Pitfalls to Avoid:**
- **PS Vita 180 MB RAM:** `fluid_meta` MUST be `Option<Arc<Vec<u8>>>` and stay `None` when all blocks in the chunk are `meta == 0`. Never eagerly allocate `16 KB` for every air/stone chunk!
- **Old worlds on disk:** Make sure `RCCHK1` chunk files still load cleanly without errors.

**Tests to Add:**
- `fluid_levels_survive_chunk_serialization_and_disk_persistence`
- `network_block_change_applies_fluid_meta_instead_of_forcing_source_level`

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
VITASDK=/usr/local/vitasdk RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C target-cpu=cortex-a9" \
  cargo check --target armv7-sony-vita-newlibeabihf -Z build-std=std,panic_abort --bin rustcraft
```

**Commit Message:** `feat(world): add Chunk.fluid_meta storage, wire/disk sync, and mesher level rendering`

---

### Phase 6B: Authoritative Scheduled Fluid Simulation (`src/features/server/sim_fluids.rs`)

**Goal:** Replace the broken ±8 player-radius fluid scan and legacy `fluid_levels` HashMaps with a scheduled tick queue implementing proper decay, falling-column draining, upgrades, and 2-source water merging.

**Files to Create / Modify:**
- **Create:** `src/features/server/sim_fluids.rs` (150–350 LOC)
- **Modify:** `src/features/server/mod.rs`, `src/features/server/simulation.rs`, `src/features/server/sim_blocks.rs`, `src/features/server/sim_interact.rs`, `src/features/server/world_store.rs`, `src/features/world/dimension.rs`, `src/features/world/world_state.rs`, `src/features/world/blocks_access.rs`, `src/features/meshing/types.rs`, `src/features/meshing/cache.rs`, `AGENTS.md`

**Checklist:**
- [x] **6B.1 Rewrite Server Fluid Simulation in `src/features/server/sim_fluids.rs`:**
  - Remove `tick_fluids_around` from `sim_blocks.rs` and delete `fluid_levels: HashMap<...>` from `ServerSimulation`, `World`, and `DimensionState`.
  - Use a **scheduled tick queue** (`VecDeque<(u64, DimensionId, IVec3)>` + dedup `HashSet<(u64, DimensionId, IVec3)>` bucketed by server tick: water updates every 5 server ticks = 0.25 s, lava every 15 ticks Overworld / 5 ticks Rether).
  - Enqueue `(dim, pos)` and its 6 neighbors whenever ANY block changes (`set_block`, explosions, sand fall, door/command).
  - **Exact Spread & Drain Rules:**
    1. **Source (`level == 8 && !falling`):** Never decays. Can spread downward as `(level = 8, falling = true)` and horizontally (`decay_step = 1` for water -> 7 blocks; `decay_step = 2` for Overworld lava -> 3 blocks; `decay_step = 1` for Rether lava -> 7 blocks).
    2. **Flowing (`level < 8` or `falling`):** Each tick, recompute target level from neighbors:
       - If block above is the same fluid: `target = 8` with `falling = true`.
       - Else `max_neighbor = max(neighbor_level_if_same_fluid_and_not_falling_or_8)`; `target = max_neighbor - decay_step`.
       - **2-source infinite water rule:** If water is non-source, has >= 2 horizontally adjacent water **sources** (`level == 8 && !falling`), AND the block below is solid or a water source, promote it to source (`level = 8, falling = false`).
       - If `target <= 0`: replace with `BlockId::Air` (`meta = 0`), enqueue 6 neighbors, mark block dirty!
       - Else if `(target, falling) != current`: update block/meta, enqueue 6 neighbors, mark block dirty!
    3. **Downward priority:** If fluid can flow into `Air` (or weaker same-fluid) directly below, spread downward first; do NOT spread horizontally unless blocked below or already a source (prevents waterfall flood blobs).
    4. **Upgrade weaker cells:** Spread into `Air` OR existing same-fluid cells whose current level `< target_level` (fixes weaker stream winning).
    5. **Lava + Water interaction:** Keep/implement Cobblestone / Obsidian / Stone conversion when lava touches water.
  - Cap fluid updates per tick at **512** (re-queue remaining entries for the next tick) so oceans cannot stall the 50 ms tick loop.
- [x] **6B.2 Update `AGENTS.md`:** Add `src/features/server/sim_fluids.rs` to Section 5.

**Pitfalls to Avoid:**
- Keep `src/features/server/sim_fluids.rs` <= 350 LOC and `sim_blocks.rs` <= 350 LOC.
- Do NOT forget to enqueue neighbors when a solid block next to water/lava is broken by mining or explosions!

**Tests to Add:**
- `water_spreads_seven_blocks_with_decreasing_levels`
- `lava_spreads_three_blocks_in_overworld_and_seven_in_rether`
- `removing_water_source_drains_horizontal_and_falling_columns_completely`
- `two_adjacent_water_sources_form_infinite_source_over_solid_block`

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
```

**Commit Message:** `fix(fluids): implement scheduled level-aware fluid simulation and remove legacy fluid maps`

---

### Phase 7: Client Cleanup, Full Regression Suite & Cross-Target Verification

**Goal:** Remove remaining split-authority client hacks when connected to `ServerCore` (both SP and MP), verify all cross-platform targets compile cleanly, and verify every test passes.

**Files to Modify:**
- `src/app/gameplay/mining.rs`
- `src/app/gameplay/vitals.rs`
- `src/app/gameplay/interact.rs`
- `src/app/gameplay/world_interact.rs`
- `src/features/net/server/tests_c.rs`
- `src/features/net/server/tests_d.rs`
- `AGENTS.md`

**Checklist:**
- [x] **7.1 Clean up client optimistic authority hacks (`mining.rs`, `vitals.rs`):**
  - In `src/app/gameplay/mining.rs:78-124`: when `self.has_server_session()`, send `AttackMob` / `StartMining` / `BlockChange` to the server and play local swing/hit sound/particles, but do **NOT** call `mob.take_damage` or mutate weapon durability locally or run `finish_breaking_block_local` + `items.truncate`.
  - In `src/app/gameplay/vitals.rs:157-177`: move player-to-player pushing under or after the `if self.has_server_session()` guard (or handle consistently without fighting server positions).
- [x] **7.2 Audit file sizes and `#[cfg]` isolation:**
  - Verify zero `#[cfg(` or `cfg!(` in `src/features/` and `src/core/` using `grep`.
  - Verify no newly edited server files exceed 400–450 LOC (`wc -l src/features/server/*.rs src/features/net/server/*.rs`).
- [x] **7.3 End-to-End Integration Tests (`tests_c.rs` / `tests_d.rs`):**
  - Full TCP E2E test: join -> sprint-jump + crouch + fall -> verify zero rubber-banding -> open chest -> move damaged pickaxe + blocks -> close -> reopen -> restart server -> verify items intact -> place water -> verify client receives `meta < 8` levels and draining works.
- [x] **7.4 Final `AGENTS.md` map check:** Confirm Section 5 matches every file in `src/features/server/`.
- [x] **7.5 Run ALL verification commands from `AGENTS.md`:**
  ```bash
  cargo check --all-targets
  cargo test --lib
  cargo test --bin rustcraft-server
  cargo check --target x86_64-pc-windows-gnu --all-targets
  VITASDK=/usr/local/vitasdk RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C target-cpu=cortex-a9" \
    cargo check --target armv7-sony-vita-newlibeabihf -Z build-std=std,panic_abort --bin rustcraft
  cargo check --target aarch64-linux-android --lib
  cargo check --target wasm32-unknown-unknown --lib
  cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation
  ```

**Commit Message:** `chore(server): remove remaining client split-authority hacks and complete stabilization verification`

---

### Phase 8: Offload Chunk Disk Load & `flate2` Compression to Background Workers (Tick-Thread Hardening)

**Goal:** Eliminate tick-thread MSPT spikes when multiple players explore simultaneously on a dedicated server by moving synchronous `persistence.load_chunk`, `flate2` chunk compression, and dirty-chunk saving off the 50 ms main tick loop.

**Files to Modify:**
- `src/features/server/world_store.rs`
- `src/features/server/chunk_stream.rs`
- `src/features/server/persistence.rs`
- `src/features/server/core.rs`

**Checklist:**
- [x] **8.1 Move `persistence.load_chunk` into the existing worker pool (`world_store.rs`):**
  - When `crate::platform::traits::capabilities().supports_threads` is `true`, let the chunk worker threads call `persistence.load_chunk(dim, cx, cz)` first and fall back to `Chunk::generate` if not found on disk — never run synchronous `std::fs::read` + zlib inflate inside `request_chunk` on the tick thread!
  - Keep the synchronous fallback path when `supports_threads == false` (WASM).
- [x] **8.2 Pre-compress `ChunkData` payloads (`flate2`) off the tick thread (`world_store.rs`, `chunk_stream.rs`):**
  - Pre-compress chunk payloads on the worker thread (or via an async compression channel) into `ServerChunk.compressed_cache: Option<Arc<Vec<u8>>>`.
  - Invalidate `compressed_cache = None` whenever `set_block` or `set_fluid_meta` modifies the chunk; re-compress lazily on a worker thread so `tick_chunk_streaming` never blocks on zlib deflate for 12 chunks/player/tick.
- [x] **8.3 Prevent autosave MSPT stalls (`persistence.rs`, `world_store.rs`):**
  - Clone dirty chunk payloads (`blocks`, `biomes`, `fluid_meta`) quickly on the tick thread (zero-copy `Arc::clone`!) and write/compress them to disk on a background save worker (or cap synchronous saves per tick if single-threaded).
- [x] **8.4 Mark `Overall Status` at the top of this file as `DONE (Phases 0–8 complete)`.**

**Pitfalls to Avoid:**
- **NEVER put `#[cfg(...)]` in `src/features/server/`** — use `crate::platform::traits::capabilities().supports_threads`.
- Ensure server shutdown (`stop` / `Drop`) joins/flushes the background save worker so no dirty chunks are lost on exit!

**Tests to Add:**
- `chunk_load_and_compress_populates_cache_and_invalidates_on_edit` (in `world_store.rs`)
- `server_shutdown_flushes_pending_dirty_chunk_saves`

**Verification Commands:**
```bash
cargo check --all-targets
cargo test --lib
cargo test --bin rustcraft-server
cargo check --target x86_64-pc-windows-gnu --all-targets
VITASDK=/usr/local/vitasdk RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C target-cpu=cortex-a9" \
  cargo check --target armv7-sony-vita-newlibeabihf -Z build-std=std,panic_abort --bin rustcraft
cargo check --target aarch64-linux-android --lib
cargo check --target wasm32-unknown-unknown --lib
cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation
```

**Commit Message:** `perf(server): offload chunk disk I/O and flate2 compression to background workers`

---

## 4. Progress Log

> **Instructions for Workers:** Append a new bullet entry at the TOP of this list after completing each phase, BEFORE committing.
>
> **Template:**
> `- **YYYY-MM-DD (Phase N, commit `<hash>`):** Short summary of what was implemented and verified. Files: `...`. Tests: `cargo test --lib` (X passed), `cargo test --bin rustcraft-server` (Y passed), cross-target checks: `...`.`

- **2026-12-03 (Phase 8, commit `(pending)`):** Created `src/features/server/world_workers.rs` (`WorldWorkerPool`) gated cleanly on `crate::platform::traits::capabilities().supports_threads` (zero `#[cfg]`): moved `persistence.load_chunk` and initial `flate2` payload compression into chunk worker threads (`LoadOrGenerate`), added background `Recompress` jobs triggered lazily via `try_get_or_queue_compressed_chunk` when `set_block`/`set_fluid_meta` invalidate `compressed_cache` (`edit_seq` stale-result protection), added bounded `sync_channel(512)` background `server_chunk_save` worker cloning `Arc` payloads on autosave (`save_world_async` / `save_dirty_async` / `unload_unused_chunks`) with synchronous fallback (`MAX_SYNC_CHUNK_SAVES_PER_TICK = 4`) when single-threaded and blocking `flush_pending_saves` + `Drop` worker join on shutdown (`save_world`), added `save_chunk_parts` in `persistence.rs`, updated `AGENTS.md`, and added `chunk_load_and_compress_populates_cache_and_invalidates_on_edit` & `server_shutdown_flushes_pending_dirty_chunk_saves` in `world_store.rs`. Files: `src/features/server/{mod.rs, world_workers.rs, world_store.rs, persistence.rs, chunk_stream.rs, core.rs}`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok), `cargo test --lib` (393 passed), `cargo test --bin rustcraft-server` (3 passed), `cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation` (1 passed), `x86_64-pc-windows-gnu` (ok), `aarch64-linux-android` (ok), `wasm32-unknown-unknown` (ok), PS Vita `armv7-sony-vita-newlibeabihf` (ok).
- **2026-12-03 (Phase 7, commit `203c635`):** Removed remaining client split-authority hacks when `has_server_session()` is active (`mining.rs`: skip local `mob.take_damage`, local durability mutation, and `finish_breaking_block_local` + `items.truncate(...)`, queueing only visual break feedback + `world.set_block` network change; `vitals.rs`: skip local player-to-player push when connected to `ServerCore`), added optional `EmbeddedServerState::world_dir` (`runner.rs`, `app/multiplayer/session.rs`), added `full_e2e_movement_chest_persistence_and_fluid_sync` TCP E2E test (`tests_d.rs`), verified zero `#[cfg(` in `src/features/`/`src/core/` and all new/refactored server files <= 435 LOC, confirmed `AGENTS.md` Section 5 map accuracy, and verified all desktop/console/mobile/WASM targets. Files: `src/app/gameplay/{mining.rs, vitals.rs}`, `src/app/multiplayer/session.rs`, `src/features/net/server/{runner.rs, tests_d.rs}`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo test --lib` (391 passed), `cargo test --bin rustcraft-server` (3 passed), `cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation` (1 passed), `x86_64-pc-windows-gnu` (ok), `aarch64-linux-android` (ok), `wasm32-unknown-unknown` (ok), PS Vita `armv7-sony-vita-newlibeabihf` (ok).
- **2026-12-03 (Phase 6B, commit `9b446cd`):** Created `src/features/server/sim_fluids.rs` implementing scheduled tick-queue fluid simulation (`MAX_FLUID_UPDATES_PER_TICK = 512`, water 5 ticks, lava 15 Overworld / 5 Rether ticks, downward-first & horizontal decay spread, upgrade of weaker cells, source removal drain of both columns and pools, 2-source infinite water over solid/source, and Lava/Water -> Stone/Cobblestone/Obsidian reactions), removed legacy `tick_fluids_around` and `fluid_levels`/`fluid_map` across `ServerSimulation`, `World`, `DimensionStorage`, and `ChunkMeshJob`/`ChunkNeighborCache`, updated `world/codec.rs` to persist non-zero `fluid_meta`, added the 4 Phase 6B tests, and updated `AGENTS.md`. Files: `src/features/server/{mod.rs, sim_fluids.rs, simulation.rs, sim_blocks.rs, sim_interact.rs, portal_tests.rs}`, `src/features/world/{dimension.rs, world_state.rs, blocks_access.rs, streaming.rs, codec.rs}`, `src/features/meshing/{types.rs, cache.rs}`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo test --lib` (390 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 6A, commit `cc67f62`):** Added lazy `Chunk.fluid_meta: Option<Arc<Vec<u8>>>` storage (`pack_fluid_meta`, `unpack_fluid_meta`, `FLUID_META_FALLING_BIT = 0x10`), extended `encode_chunk_payload`/`decode_chunk_payload` + `RCCHK2` disk persistence (preserving `RCCHK1` fallback), threaded `fluid_meta` through `LocalChunkArc` / `ChunkArc` / `set_network_block_with_meta` / `BlockChange.meta`, updated `ChunkNeighborCache` & mesher (`emit.rs`) for `fluid_meta` levels and falling fluid heights, and added the 2 Phase 6A tests (`fluid_levels_survive_chunk_serialization_and_disk_persistence` and `network_block_change_applies_fluid_meta_instead_of_forcing_source_level`). Files: `src/features/world/{chunk.rs, blocks_access.rs, streaming.rs, tests_world.rs}`, `src/features/meshing/{types.rs, cache.rs, emit.rs}`, `src/features/server/{core.rs, world_store.rs, persistence.rs, chunk_stream.rs, local_session.rs, local_session_save.rs, local_session_tests.rs}`, `src/features/net/server/tests_b.rs`, `src/app/{session_bridge.rs, gameplay/net_sync_events.rs}`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), PS Vita `armv7-sony-vita-newlibeabihf` `cargo check` (ok), `cargo test --lib` (386 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 5, commit `3e04ccd`):** Fixed all 6 chest & container item-loss root causes: wired live `local_session.tick(dt)` / `process_network_events` application while `Inventory`/`Chest`/`Furnace` UIs are open (`frame.rs`, `net_sync.rs`), added initial sync gating & dirty-only close sync (`world_interact.rs`, `chest_furnace.rs`), added `ChestData::add_stack` and damageable durability preservation (`tile_entity.rs`, `ops.rs`), added dedicated-server `RCCNT1` `containers.dat` persistence (`persistence_containers.rs`), LAN `EmbeddedServerState` chest/furnace transfer (`runner.rs`, `session.rs`), SP `RUSTCRAFT10` durability codec preserving `RUSTCRAFT9` compatibility (`codec.rs`), disabled fake client loot when `is_remote_world` (`blocks_access.rs`), added optimistic `container_revs` / `base_rev` revision guard + furnace tick change sync (`simulation.rs`, `inventory_containers.rs`, `net_sync_events.rs`), added cursor return/chest/drop handling (`finalize_container_close` + cursor drop in `entities.rs`) and unconditional craft `InventorySync`, plus 5 container regression tests and `AGENTS.md` map update. Files: `src/app/{mod.rs, init.rs, frame.rs, session_bridge.rs, containers/chest_furnace.rs, gameplay/{net_sync.rs, net_sync_events.rs, world_interact.rs}, multiplayer/session.rs}`, `src/features/player/inventory/ops.rs`, `src/features/world/{tile_entity.rs, blocks_access.rs, codec.rs}`, `src/features/server/{mod.rs, core.rs, persistence.rs, persistence_containers.rs, simulation.rs, sim_interact.rs, inventory_containers.rs, replication.rs, entities.rs, packet_dispatch.rs, local_session.rs, inventory_tests.rs}`, `src/features/net/client/state.rs`, `src/features/net/server/{runner.rs, tests_a..d.rs}`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo test --lib` (384 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 4, commit `bc6e182`):** Implemented Teleport sequence ID / ack loop prevention (`next_teleport_id`, `pending_teleport_id`, 2.0 s re-emit, velocity reset + `last_acknowledged_teleport_id` on client), aligned speed/gravity/budget caps (walk `6.5`, sprint `12.0`, fly `26.0`, separate `55.0` m/s downward cap, tick-coalesced credit bucket, non-zero baseline budget on correction, knockback credit in `apply_player_damage`), made `player_position_collides` and `tick_player_vitals` crouch-aware, added AABB ground support / AABB ladder / `Kelp`+`Seagrass` / `ServerWorld::has_chunk` unloaded-chunk guard, added smooth `RemotePlayer` yaw/pitch interpolation (`lerp_angle`), split unit tests into `src/features/server/movement_auth_tests.rs` (+6 Phase 4 tests), and updated `AGENTS.md`. Files: `src/features/server/{mod.rs, core.rs, world_store.rs, packet_dispatch.rs, commands_effects.rs, player_state.rs, movement_auth.rs, movement_auth_tests.rs, local_session.rs}`, `src/features/net/client/{state.rs, recv.rs}`, `src/features/net/server/tests_b.rs`, `src/app/gameplay/net_sync_events.rs`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo check --target wasm32-unknown-unknown --lib` (ok, 0 warnings), `cargo test --lib` (379 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 3, commit `1df7908`):** Bumped `PROTOCOL_VERSION` to `8`, added `teleport_id`/`last_teleport_id`, `InventorySync`/`ContainerSync` `rev` and `ContainerAction` (`base_rev`, `inv_rev`), `ServerPacket::BlockChange.meta`, replaced `ClientPacket::PlayerData` with `ClientPacket::InventoryRearrange` (preserving disk record codec via `encode_player_data_record`/`decode_player_data_record`), removed `ServerPacket::GrantItem` in favor of server inventory mutation + `PlayerDirty::INVENTORY`, and removed client periodic `PlayerData` upload. Files: `src/features/net/protocol/{types.rs, codec.rs, mod.rs, tests.rs}`, `src/features/net/client/{state.rs, recv.rs}`, `src/features/net/server/{config.rs, tests_a.rs, tests_b.rs, tests_c.rs, tests_d.rs}`, `src/features/server/{inventory_auth.rs, packet_dispatch.rs, replication.rs, commands_admin.rs, commands_effects.rs, entities.rs, entities_arrows.rs, movement_auth.rs, player_state.rs, inventory_containers.rs, sim_interact.rs, inventory_use.rs, local_session.rs, entity_tests.rs}`, `src/app/{session_bridge.rs, multiplayer/menu.rs, multiplayer/session.rs, gameplay/net_sync.rs, gameplay/net_sync_events.rs}`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo test --lib` (373 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 2B, commit `aeb96e9`):** Aligned `LocalServerSession` to fixed 20 Hz (`0.05` s accumulator capped at `0.25` s), routed `from_world` through `ServerCore::on_player_join` and all `send_*` calls through `ServerCore::handle_client_packet`, unified SP/MP client packet handling into `RustCraftApp::apply_server_packet` (fixing `request_release_mouse` on SP death), and added 2 unit tests in `local_session_tests.rs`. Files: `src/features/server/{local_session.rs, local_session_tests.rs}`, `src/app/{types.rs, session_bridge.rs}`, `src/app/gameplay/{net_sync.rs, net_sync_events.rs}`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok), `cargo test --lib` (373 passed), `cargo test --bin rustcraft-server` (3 passed), `cargo check --target wasm32-unknown-unknown --lib` (ok).
- **2026-12-03 (Phase 2A, commit `ec6f21a`):** Created `src/features/server/movement_auth.rs` (345 LOC) and `src/features/server/packet_dispatch.rs` (336 LOC) using `core.sim_time` (`f64`, zero `Instant` for WASM safety), moved `on_player_join` and `handle_client_packet` into `ServerCore`, removed shadowed state from `ConnectedClient` in `config.rs`/`dispatch.rs`/`runner.rs`, slimmed `client_io.rs` to 291 LOC, added unit tests in `inventory_tests.rs`, and updated `AGENTS.md`. Files: `src/features/server/{mod.rs, core.rs, movement_auth.rs, packet_dispatch.rs, commands_effects.rs, player_state.rs, inventory_tests.rs}`, `src/features/net/server/{client_io.rs, config.rs, dispatch.rs, runner.rs, tests_b.rs}`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok), `cargo test --lib` (371 passed), `cargo test --bin rustcraft-server` (3 passed), `cargo check --target wasm32-unknown-unknown --lib` (ok).
- **2026-12-03 (Phase 1, commit `505678a`):** Created `src/features/server/replication.rs` (`Replicated<T>`, `PlayerDirty`, `WorldDirty`, `ReplicationHub`, `flush_replication`), wired dirty-flag coalescing into `ServerCore::tick` and `ServerCore::drain_outgoing`, replaced scattered inventory/vitals/permissions/block/container/time/weather emits with dirty marks (scoping `ContainerSync` and `BlockChange` to players with the chunk loaded), and added 3 replication unit tests. Files: `src/features/server/replication.rs`, `src/features/server/mod.rs`, `src/features/server/core.rs`, `src/features/server/inventory_auth.rs`, `src/features/server/inventory_containers.rs`, `src/features/server/chunk_stream.rs`, `src/features/server/portals.rs`, `src/features/server/simulation.rs`, `src/features/server/sim_interact.rs`, `AGENTS.md`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok, 0 warnings), `cargo test --lib` (370 passed), `cargo test --bin rustcraft-server` (3 passed).
- **2026-12-03 (Phase 0, commit `be75fc5`):** Enabled `TCP_NODELAY` on accepted sockets, added end-of-tick TCP `flush_outgoing()` with unified `disconnect_client`, drained `read()` until `WouldBlock` (256 KB/tick cap), deduplicated `PlayerPosUpdate` per player per tick, removed duplicate `save_world()` in `RequestSaveAll` dispatch (keeping `/save-all` world save), and stopped synchronous `playerdata/*.dat` disk writes on `ClientPacket::PlayerData`. Files: `src/features/net/server/runner.rs`, `src/features/net/server/client_io.rs`, `src/features/net/server/dispatch.rs`, `src/features/server/commands.rs`, `src/features/net/server/tests_c.rs`, `SERVER_STABILIZATION_PLAN.md`. Tests: `cargo check --all-targets` (ok), `cargo test --lib` (367 passed), `cargo test --bin rustcraft-server` (3 passed).
