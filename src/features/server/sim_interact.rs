//! Autorytatywne interakcje ze światem i kontenerami w `ServerCore` (`InteractBlock`, `ContainerUpdate`).

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, HudOverlayOp, ServerPacket, WORLD_EVENT_CLICK,
    WORLD_EVENT_DOOR_TOGGLE,
};
use crate::features::world::{
    ChestData, DimensionId, FurnaceData, WeatherType, CARDINAL_OFFSETS, CROP_MAX_STAGE,
};

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::{
    consume_prefer_selected, damage_held_tool, emit_inventory_sync, stack_to_net,
};
use super::portals::broadcast_dim_block_change;
use super::sim_blocks::{grow_sapling_tree, update_ruststone_network};
use super::sim_fluids::schedule_fluid_and_neighbors;
use super::simulation::prime_tnt;

pub(super) fn chest_to_snapshot(pos: IVec3, chest: &ChestData) -> ChestSnapshot {
    ChestSnapshot {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        items: chest.items.map(stack_to_net),
    }
}

pub(super) fn furnace_to_snapshot(pos: IVec3, f: &FurnaceData) -> FurnaceSnapshot {
    FurnaceSnapshot {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        input: stack_to_net(f.input),
        fuel: stack_to_net(f.fuel),
        output: stack_to_net(f.output),
        burn_time_remaining: f.burn_time_remaining,
        burn_time_total: f.burn_time_total,
        cook_progress: f.cook_progress,
    }
}

pub(super) fn on_block_changed(
    core: &mut ServerCore,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
    new_block: BlockId,
) {
    if new_block == BlockId::Sand {
        core.sim.active_sand.insert((dim, pos));
    } else {
        core.sim.active_sand.remove(&(dim, pos));
    }
    if matches!(new_block, BlockId::Water | BlockId::Lava) {
        core.world.set_fluid_meta(dim, pos, 0);
    }
    schedule_fluid_and_neighbors(core, dim, pos);
    let drop_spread_vel = |slot_idx: usize| {
        let hash = (pos.x as u32).wrapping_mul(73856093)
            ^ (pos.y as u32).wrapping_mul(19349663)
            ^ (pos.z as u32).wrapping_mul(83492791)
            ^ ((slot_idx as u32).wrapping_add(1)).wrapping_mul(2654435761);
        let angle = (hash % 360) as f32 * (std::f32::consts::TAU / 360.0);
        let speed = 0.7 + ((hash >> 9) % 100) as f32 / 100.0 * 1.1;
        let vy = 2.4 + ((hash >> 17) % 100) as f32 / 100.0 * 0.9;
        Vec3::new(angle.cos() * speed, vy, angle.sin() * speed)
    };
    if new_block == BlockId::Chest && prev_block != BlockId::Chest {
        // DLACZEGO: Skrzynie postawione przez gracza zaczynają puste, a naturalne (nieobecne w `sim.chests`)
        // otrzymują gwarantowany loot kontekstowy przy pierwszym otwarciu.
        core.sim.chests.insert((dim, pos), ChestData::new());
    }
    if prev_block == BlockId::Chest && new_block != BlockId::Chest {
        if let Some(chest) = core.sim.chests.remove(&(dim, pos)) {
            let center = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5);
            for (slot_idx, stack) in chest.items.into_iter().enumerate() {
                if let Some(stack) = stack {
                    if stack.block != BlockId::Air && stack.count > 0 {
                        core.entities.spawn_item(
                            dim,
                            center,
                            drop_spread_vel(slot_idx),
                            stack.block,
                            stack.count,
                        );
                    }
                }
            }
        }
        core.sim.container_revs.remove(&(dim, pos));
    }
    if matches!(prev_block, BlockId::Furnace | BlockId::FurnaceLit)
        && !matches!(new_block, BlockId::Furnace | BlockId::FurnaceLit)
    {
        if let Some(f) = core.sim.furnaces.remove(&(dim, pos)) {
            let center = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5);
            for (slot_idx, stack) in [f.input, f.fuel, f.output].into_iter().enumerate() {
                if let Some(stack) = stack {
                    if stack.block != BlockId::Air && stack.count > 0 {
                        core.entities.spawn_item(
                            dim,
                            center,
                            drop_spread_vel(slot_idx),
                            stack.block,
                            stack.count,
                        );
                    }
                }
            }
        }
        core.sim.container_revs.remove(&(dim, pos));
    }
    if matches!(
        prev_block,
        BlockId::RustStone
            | BlockId::RustStoneWireLit
            | BlockId::RustStoneBlock
            | BlockId::Lever
            | BlockId::LeverOn
            | BlockId::Button
            | BlockId::ButtonPressed
            | BlockId::PressurePlate
            | BlockId::PressurePlatePressed
    ) || matches!(
        new_block,
        BlockId::RustStone
            | BlockId::RustStoneWireLit
            | BlockId::RustStoneBlock
            | BlockId::RustStoneLamp
            | BlockId::RustStoneLampLit
            | BlockId::Door
            | BlockId::DoorOpen
            | BlockId::Lever
            | BlockId::LeverOn
            | BlockId::Button
            | BlockId::ButtonPressed
            | BlockId::PressurePlate
            | BlockId::PressurePlatePressed
            | BlockId::Tnt
    ) {
        update_ruststone_network(core, dim, pos, 16);
    }
    for off in CARDINAL_OFFSETS {
        if core.world.get_block(dim, pos + off) == BlockId::Sand {
            core.sim.active_sand.insert((dim, pos + off));
        }
    }
}

pub const SLEEP_MONSTER_RADIUS_XZ: f32 = 8.0;
pub const SLEEP_MONSTER_RADIUS_Y: f32 = 5.0;

fn has_nearby_hostile_mob(
    core: &ServerCore,
    dim: DimensionId,
    bed_center: Vec3,
    is_night: bool,
) -> bool {
    core.entities.mob_manager(dim).mobs.iter().any(|m| {
        if m.is_dead || m.despawn_pending || !m.kind.is_hostile() {
            return false;
        }
        if m.kind == MobKind::Spider && !is_night && m.player_anger_timer <= 0.0 {
            return false;
        }
        (m.pos.x - bed_center.x).abs() <= SLEEP_MONSTER_RADIUS_XZ
            && (m.pos.z - bed_center.z).abs() <= SLEEP_MONSTER_RADIUS_XZ
            && (m.pos.y - bed_center.y).abs() <= SLEEP_MONSTER_RADIUS_Y
    })
}

/// Computes the required number of sleeping Overworld players for `sleep_percentage` (0..=100).
#[inline]
pub(crate) fn required_sleepers(total_overworld: usize, sleep_percentage: u8) -> usize {
    if total_overworld == 0 {
        return 0;
    }
    if sleep_percentage == 0 {
        return 1;
    }
    ((total_overworld * (sleep_percentage.min(100) as usize)) + 99) / 100
}

fn broadcast_sleep_status_to_overworld(core: &mut ServerCore, msg: String) {
    let recipients: Vec<u32> = core
        .players
        .iter()
        .filter(|(_, p)| p.dimension == DimensionId::Overworld.to_u8())
        .map(|(&pid, _)| pid)
        .collect();
    for pid in recipients {
        core.emit(ServerOutgoing::ToPlayer(
            pid,
            ServerPacket::ChatMessage {
                sender: "Server".into(),
                text: msg.clone(),
                is_system: true,
            },
        ));
        core.emit(ServerOutgoing::ToPlayer(
            pid,
            ServerPacket::HudOverlay {
                op: HudOverlayOp::ActionBar {
                    text: msg.clone(),
                    duration: 3.0,
                },
            },
        ));
    }
}

pub(crate) fn evaluate_sleep_threshold(core: &mut ServerCore, trigger_player: Option<u32>) {
    let is_night = core.time_of_day > 260.0 || core.time_of_day < 90.0;
    let is_storm = core.sim.weather.is_raining();
    if !is_night && !is_storm {
        for p in core.players.values_mut() {
            p.is_sleeping = false;
            p.sleep_bed_pos = None;
        }
        return;
    }

    let overworld_u8 = DimensionId::Overworld.to_u8();
    let mut total_overworld = 0usize;
    let mut sleeping = 0usize;
    for p in core.players.values() {
        if p.dimension == overworld_u8 && !p.is_dead && p.gamemode != 3 {
            total_overworld += 1;
            if p.is_sleeping {
                sleeping += 1;
            }
        }
    }
    if sleeping == 0 {
        return;
    }

    let needed = required_sleepers(total_overworld, core.config.sleep_percentage);
    if sleeping >= needed {
        core.time_of_day = 120.0;
        core.sim.weather.set_weather(WeatherType::Clear, None);
        core.weather_type = 0;
        core.weather_timer = core.sim.weather.timer;
        core.replication
            .mark_world(super::replication::WorldDirty::TIME);
        core.replication
            .mark_world(super::replication::WorldDirty::WEATHER);

        let mut healed_ids = Vec::new();
        let mut sleeper_ids = Vec::new();
        for p in core.players.values_mut() {
            if p.is_sleeping {
                sleeper_ids.push(p.id);
                let health = (p.health + 4.0).min(p.max_health);
                if health > p.health {
                    p.health = health;
                    healed_ids.push(p.id);
                }
            }
            p.is_sleeping = false;
            p.sleep_bed_pos = None;
        }
        for pid in healed_ids {
            core.send_vitals(pid);
        }
        for pid in sleeper_ids {
            core.send_system(Some(pid), "You slept. Your respawn point is set.");
        }
        if total_overworld > 1 {
            let msg = crate::core::i18n::t_fmt(
                "sleep.skipped",
                &[&sleeping.to_string(), &total_overworld.to_string()],
            );
            broadcast_sleep_status_to_overworld(core, msg);
        }
    } else if trigger_player.is_some() {
        let msg = crate::core::i18n::t_fmt(
            "sleep.progress",
            &[
                &sleeping.to_string(),
                &total_overworld.to_string(),
                &needed.to_string(),
            ],
        );
        broadcast_sleep_status_to_overworld(core, msg);
    }
}

pub(super) fn handle_interact_block(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: i32,
    y: i32,
    z: i32,
) -> Result<(), &'static str> {
    let (p_pos, initial_gm, initial_held) = {
        let p = core.players.get(&player_id).ok_or("Unknown player")?;
        if p.is_dead || p.dimension != dimension || p.gamemode == 3 {
            return Err("Invalid player interact state");
        }
        (Vec3::new(p.x, p.y, p.z), p.gamemode, p.held_block())
    };
    let pos = IVec3::new(x, y, z);
    let center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
    let max_reach_sq = if initial_gm == 1 { 7.5 * 7.5 } else { 6.5 * 6.5 };
    if (center - p_pos).length_sq() > max_reach_sq {
        return Err("Interact out of range");
    }
    let dim = DimensionId::from_u8(dimension);
    if core.api.regions.effective_flags_at_block(dim, pos).interact == Some(false) {
        return Err("Interaction is disabled in this region");
    }
    let block = core.world.get_block(dim, pos);
    let mut interact_event = super::api::ServerEvent::BlockInteract(
        super::api::BlockInteractEvent {
            player_id,
            dimension: dim,
            pos,
            block,
            held_item: initial_held,
            cancelled: false,
            cancel_vanilla: false,
        },
    );
    core.dispatch_event(&mut interact_event);
    if let super::api::ServerEvent::BlockInteract(ev) = interact_event {
        if ev.cancelled || ev.cancel_vanilla {
            return Ok(());
        }
    }
    let (gm, held) = core
        .players
        .get(&player_id)
        .map(|p| (p.gamemode, p.held_block()))
        .unwrap_or((initial_gm, initial_held));
    match core.world.get_block(dim, pos) {
        b @ (BlockId::Door | BlockId::DoorOpen) => {
            let new_blk = if b == BlockId::Door {
                BlockId::DoorOpen
            } else {
                BlockId::Door
            };
            if core.world.set_block(dim, pos, new_blk) {
                broadcast_dim_block_change(core, dim, pos, new_blk);
            }
            for other_y in [y + 1, y - 1] {
                let opos = IVec3::new(x, other_y, z);
                if matches!(core.world.get_block(dim, opos), BlockId::Door | BlockId::DoorOpen)
                    && core.world.set_block(dim, opos, new_blk)
                {
                    broadcast_dim_block_change(core, dim, opos, new_blk);
                }
            }
            core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_DOOR_TOGGLE,
                dimension,
                x: center.x,
                y: center.y,
                z: center.z,
                param: u32::from(new_blk == BlockId::DoorOpen),
            }));
        }
        b @ (BlockId::Lever | BlockId::LeverOn) => {
            let new_blk = if b == BlockId::Lever {
                BlockId::LeverOn
            } else {
                BlockId::Lever
            };
            if core.world.set_block(dim, pos, new_blk) {
                broadcast_dim_block_change(core, dim, pos, new_blk);
                core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                    event_kind: WORLD_EVENT_CLICK,
                    dimension,
                    x: center.x,
                    y: center.y,
                    z: center.z,
                    param: 0,
                }));
                update_ruststone_network(core, dim, pos, 16);
            }
        }
        BlockId::Button => {
            if core.world.set_block(dim, pos, BlockId::ButtonPressed) {
                broadcast_dim_block_change(core, dim, pos, BlockId::ButtonPressed);
                core.sim.button_timers.insert((dim, pos), 1.0);
                core.emit(ServerOutgoing::Broadcast(ServerPacket::WorldEvent {
                    event_kind: WORLD_EVENT_CLICK,
                    dimension,
                    x: center.x,
                    y: center.y,
                    z: center.z,
                    param: 0,
                }));
                update_ruststone_network(core, dim, pos, 16);
            }
        }
        BlockId::Chest => {
            if core.sim.container_rev(dim, pos) == 0 {
                core.sim.bump_container_rev(dim, pos);
            }
            let rev = core.sim.container_rev(dim, pos);
            if !core.sim.chests.contains_key(&(dim, pos)) {
                let mut surrounding = Vec::with_capacity(64);
                for dy in -2..=2 {
                    for dz in -2..=2 {
                        for dx in -2..=2 {
                            if dx == 0 && dy == 0 && dz == 0 {
                                continue;
                            }
                            let b = core.world.get_block(dim, pos + IVec3::new(dx, dy, dz));
                            if b != BlockId::Air {
                                surrounding.push(b);
                            }
                        }
                    }
                }
                let loot = ChestData::generate_for_context(
                    core.world.seed,
                    pos,
                    dim == DimensionId::Rether,
                    &surrounding,
                );
                core.sim.chests.insert((dim, pos), loot);
            }
            let snap = {
                let chest = core
                    .sim
                    .chests
                    .entry((dim, pos))
                    .or_insert_with(ChestData::new);
                chest_to_snapshot(pos, chest)
            };
            core.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ContainerSync {
                    rev,
                    dimension,
                    kind: 1,
                    x,
                    y,
                    z,
                    chest: Some(snap),
                    furnace: None,
                },
            ));
        }
        BlockId::Furnace | BlockId::FurnaceLit => {
            if core.sim.container_rev(dim, pos) == 0 {
                core.sim.bump_container_rev(dim, pos);
            }
            let rev = core.sim.container_rev(dim, pos);
            let snap = {
                let furnace = core
                    .sim
                    .furnaces
                    .entry((dim, pos))
                    .or_insert_with(FurnaceData::new);
                furnace_to_snapshot(pos, furnace)
            };
            core.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ContainerSync {
                    rev,
                    dimension,
                    kind: 2,
                    x,
                    y,
                    z,
                    chest: None,
                    furnace: Some(snap),
                },
            ));
        }
        BlockId::Bed => {
            if dim != DimensionId::Overworld {
                core.send_system(
                    Some(player_id),
                    "You can only sleep in the Overworld.",
                );
                return Ok(());
            }
            core.set_player_spawn_point(player_id, Some((x, y, z)));
            let is_night = core.time_of_day > 260.0 || core.time_of_day < 90.0;
            let is_storm = core.sim.weather.is_raining();
            if is_night || is_storm {
                let bed_center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
                if has_nearby_hostile_mob(core, dim, bed_center, is_night) {
                    core.send_system(
                        Some(player_id),
                        crate::core::i18n::t("sleep.monsters_nearby"),
                    );
                    return Ok(());
                }
                if let Some(p) = core.players.get_mut(&player_id) {
                    p.is_sleeping = true;
                    p.sleep_bed_pos = Some(pos);
                }
                evaluate_sleep_threshold(core, Some(player_id));
            } else {
                core.send_system(
                    Some(player_id),
                    "Respawn point set. You can only sleep at night or during a storm.",
                );
            }
        }
        BlockId::Tnt => {
            if gm == 1 || held == Some(BlockId::FlintAndSteel) {
                prime_tnt(core, dim, pos);
                if matches!(gm, 0 | 2) {
                    let _ = damage_held_tool(core, player_id, 1);
                }
            }
        }
        BlockId::Sapling
        | BlockId::SpruceSapling
        | BlockId::JungleSapling
        | BlockId::BirchSapling => {
            if gm == 1 || held == Some(BlockId::BoneMeal) {
                let is_survival = matches!(gm, 0 | 2);
                if grow_sapling_tree(core, dim, pos) {
                    if is_survival && consume_prefer_selected(core, player_id, BlockId::BoneMeal) {
                        emit_inventory_sync(core, player_id);
                    }
                } else if is_survival {
                    // Cofnij optymistyczne zużycie mączki kostnej na kliencie, gdy sadzonka nie miała miejsca.
                    emit_inventory_sync(core, player_id);
                }
            }
        }
        crop @ (BlockId::WheatCrop | BlockId::CarrotCrop | BlockId::PotatoCrop) => {
            if gm == 1 || held == Some(BlockId::BoneMeal) {
                let is_survival = matches!(gm, 0 | 2);
                let stage = core.world.get_crop_stage(dim, pos);
                if stage < CROP_MAX_STAGE {
                    let hash = (pos.x as u32).wrapping_mul(73856093)
                        ^ (pos.y as u32).wrapping_mul(19349663)
                        ^ (pos.z as u32).wrapping_mul(83492791)
                        ^ (core.sim.sim_tick as u32).wrapping_mul(2654435761);
                    let boost = 2 + (hash % 3) as u8;
                    let next_stage = stage.saturating_add(boost).min(CROP_MAX_STAGE);
                    if core.world.set_crop_stage(dim, pos, next_stage) {
                        core.mark_block_dirty(dim, pos, crop, next_stage);
                        if is_survival
                            && consume_prefer_selected(core, player_id, BlockId::BoneMeal)
                        {
                            emit_inventory_sync(core, player_id);
                        }
                    }
                } else if is_survival {
                    emit_inventory_sync(core, player_id);
                }
            }
        }
        _ => {}
    }
    Ok(())
}
