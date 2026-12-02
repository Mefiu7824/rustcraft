//! Autorytatywne interakcje ze światem i kontenerami w `ServerCore` (`InteractBlock`, `ContainerUpdate`).

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, PlayerItemStack, ServerPacket, WORLD_EVENT_CLICK,
    WORLD_EVENT_DOOR_TOGGLE,
};
use crate::features::player::ItemStack;
use crate::features::world::{ChestData, DimensionId, FurnaceData, WeatherType, CARDINAL_OFFSETS};

use super::core::{ServerCore, ServerOutgoing};
use super::portals::broadcast_dim_block_change;
use super::sim_blocks::update_ruststone_network;

fn stack_to_net(stack: Option<ItemStack>) -> Option<PlayerItemStack> {
    stack.map(|s| PlayerItemStack {
        block: s.block.to_u8(),
        count: s.count,
        durability: s.durability,
    })
}

fn stack_from_net(stack: Option<PlayerItemStack>) -> Option<ItemStack> {
    stack.and_then(|s| {
        let block = BlockId::from_u8(s.block);
        (block != BlockId::Air && s.count > 0)
            .then(|| ItemStack::with_durability(block, s.count.min(64), s.durability))
    })
}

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
        core.sim.fluid_levels.insert((dim, pos), 8);
    } else {
        core.sim.fluid_levels.remove(&(dim, pos));
    }
    if prev_block == BlockId::Chest && new_block != BlockId::Chest {
        if let Some(chest) = core.sim.chests.remove(&(dim, pos)) {
            let center = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5);
            for stack in chest.items.into_iter().flatten() {
                core.entities
                    .spawn_item(dim, center, Vec3::new(0.0, 2.5, 0.0), stack.block, stack.count);
            }
        }
    }
    if matches!(prev_block, BlockId::Furnace | BlockId::FurnaceLit)
        && !matches!(new_block, BlockId::Furnace | BlockId::FurnaceLit)
    {
        if let Some(f) = core.sim.furnaces.remove(&(dim, pos)) {
            let center = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5);
            for stack in [f.input, f.fuel, f.output].into_iter().flatten() {
                core.entities
                    .spawn_item(dim, center, Vec3::new(0.0, 2.5, 0.0), stack.block, stack.count);
            }
        }
    }
    if matches!(
        prev_block,
        BlockId::RustStone | BlockId::RustStoneWireLit | BlockId::RustStoneBlock | BlockId::Lever | BlockId::LeverOn
    ) || matches!(
        new_block,
        BlockId::RustStone
            | BlockId::RustStoneWireLit
            | BlockId::RustStoneBlock
            | BlockId::Lever
            | BlockId::LeverOn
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

pub(super) fn handle_interact_block(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    x: i32,
    y: i32,
    z: i32,
) -> Result<(), &'static str> {
    let p = core.players.get(&player_id).ok_or("Unknown player")?;
    if p.is_dead || p.dimension != dimension {
        return Err("Invalid player interact state");
    }
    let pos = IVec3::new(x, y, z);
    let center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
    if (center - Vec3::new(p.x, p.y, p.z)).length_sq() > 8.0 * 8.0 {
        return Err("Interact out of range");
    }
    let dim = DimensionId::from_u8(dimension);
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
            let snap = {
                let chest = core.sim.chests.entry((dim, pos)).or_insert_with(ChestData::new);
                chest_to_snapshot(pos, chest)
            };
            core.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::ContainerSync {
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
            core.set_player_spawn_point(player_id, Some((x, y, z)));
            let is_night = core.time_of_day > 260.0 || core.time_of_day < 90.0;
            let is_storm = core.sim.weather.is_raining();
            if is_night || is_storm {
                core.time_of_day = 120.0;
                core.sim.weather.set_weather(WeatherType::Clear, None);
                core.weather_type = 0;
                core.weather_timer = core.sim.weather.timer;
                core.emit(ServerOutgoing::Broadcast(ServerPacket::TimeSync {
                    time_of_day: core.time_of_day,
                }));
                let weather = core.sim.weather_snapshot();
                core.emit(ServerOutgoing::Broadcast(ServerPacket::WeatherSync { weather }));
            }
        }
        _ => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_container_update(
    core: &mut ServerCore,
    player_id: u32,
    dimension: u8,
    kind: u8,
    x: i32,
    y: i32,
    z: i32,
    chest: Option<ChestSnapshot>,
    furnace: Option<FurnaceSnapshot>,
) -> Result<(), &'static str> {
    let p = core.players.get(&player_id).ok_or("Unknown player")?;
    if p.is_dead || p.dimension != dimension {
        return Err("Invalid container updater state");
    }
    let pos = IVec3::new(x, y, z);
    let center = Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
    if (center - Vec3::new(p.x, p.y, p.z)).length_sq() > 8.0 * 8.0 {
        return Err("Container out of reach");
    }
    let dim = DimensionId::from_u8(dimension);
    match kind {
        1 if core.world.get_block(dim, pos) == BlockId::Chest => {
            let snap = chest.ok_or("Missing chest payload")?;
            let data = ChestData {
                items: snap.items.map(stack_from_net),
            };
            let out_snap = chest_to_snapshot(pos, &data);
            core.sim.chests.insert((dim, pos), data);
            core.emit(ServerOutgoing::Broadcast(ServerPacket::ContainerSync {
                dimension,
                kind: 1,
                x,
                y,
                z,
                chest: Some(out_snap),
                furnace: None,
            }));
        }
        2 if matches!(core.world.get_block(dim, pos), BlockId::Furnace | BlockId::FurnaceLit) => {
            let snap = furnace.ok_or("Missing furnace payload")?;
            let data = FurnaceData {
                input: stack_from_net(snap.input),
                fuel: stack_from_net(snap.fuel),
                output: stack_from_net(snap.output),
                burn_time_remaining: snap.burn_time_remaining.max(0.0),
                burn_time_total: snap.burn_time_total.max(0.0),
                cook_progress: snap.cook_progress.max(0.0),
            };
            let out_snap = furnace_to_snapshot(pos, &data);
            core.sim.furnaces.insert((dim, pos), data);
            core.emit(ServerOutgoing::Broadcast(ServerPacket::ContainerSync {
                dimension,
                kind: 2,
                x,
                y,
                z,
                chest: None,
                furnace: Some(out_snap),
            }));
        }
        _ => return Err("Container block mismatch"),
    }
    Ok(())
}
