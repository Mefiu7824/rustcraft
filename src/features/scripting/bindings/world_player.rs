//! Wiązania domenowe Lua dla `players`, uchwytu obiektowego gracza (`p:*`), `worlds`, `regions` i `entities`.
//! Wszystkie mutacje przechodzą przez autorytatywny `ServerCore` oraz system replikacji `PlayerDirty` / `ReplicationHub`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::server::api::{OwnerId, RegionFlags};
use crate::features::server::{
    parse_gamemode, parse_mob_kind, PlayerDirty, ServerCore, ServerOutgoing,
};
use crate::features::world::DimensionId;

use super::super::host::ScriptPlugin;
use super::super::lua::{LuaError, LuaValue, LuaVm, TableId};
use super::super::store::{lua_to_store, store_to_lua};
use super::{HostAction, HostFn};

const MAX_FILL_VOLUME: usize = 4_096;

/// Tworzy obiektowy uchwyt gracza Lua z polami stanu i metatabelą metod (`p:send_message`, `p:teleport`, ...).
pub fn build_player_handle(
    vm: &mut LuaVm,
    core: &ServerCore,
    player_mt: TableId,
    player_id: u32,
) -> Result<LuaValue, LuaError> {
    let Some(p) = core.players.get(&player_id) else {
        return Ok(LuaValue::Nil);
    };
    let t = vm.new_table()?;
    vm.table_set_str(t, "id", LuaValue::Int(p.id as i64))?;
    vm.table_set_str(t, "name", LuaValue::Str(p.nickname.clone()))?;
    vm.table_set_str(t, "x", LuaValue::Float(p.x as f64))?;
    vm.table_set_str(t, "y", LuaValue::Float(p.y as f64))?;
    vm.table_set_str(t, "z", LuaValue::Float(p.z as f64))?;
    vm.table_set_str(t, "dimension", LuaValue::Int(p.dimension as i64))?;
    vm.table_set_str(t, "health", LuaValue::Float(p.health as f64))?;
    vm.table_set_str(t, "max_health", LuaValue::Float(p.max_health as f64))?;
    vm.table_set_str(t, "hunger", LuaValue::Float(p.hunger as f64))?;
    vm.table_set_str(t, "gamemode", LuaValue::Int(p.gamemode as i64))?;
    vm.table_set_str(
        t,
        "permission_level",
        LuaValue::Int(p.permission_level.to_u8() as i64),
    )?;
    vm.table_set_str(t, "is_dead", LuaValue::Bool(p.is_dead))?;
    vm.table_set_str(t, "allow_fly", LuaValue::Bool(p.allow_fly))?;
    vm.table_set_str(t, "god_mode", LuaValue::Bool(p.god_mode))?;
    if let Some(team_id) = core.api.teams.player_team(player_id) {
        vm.table_set_str(t, "team", LuaValue::Str(team_id.to_string()))?;
    }
    vm.set_metatable(t, Some(player_mt))?;
    Ok(LuaValue::Table(t))
}

/// Tworzy lekki uchwyt wymiaru świata (`ev.world:spawn_particles(...)`, `ev.world:set_block(...)`).
pub fn build_world_handle(
    vm: &mut LuaVm,
    world_mt: TableId,
    dim: DimensionId,
) -> Result<LuaValue, LuaError> {
    let t = vm.new_table()?;
    vm.table_set_str(t, "dimension", LuaValue::Int(dim.to_u8() as i64))?;
    let name = if dim == DimensionId::Rether {
        "rether"
    } else {
        "overworld"
    };
    vm.table_set_str(t, "name", LuaValue::Str(name.to_string()))?;
    vm.set_metatable(t, Some(world_mt))?;
    Ok(LuaValue::Table(t))
}

pub(super) fn handle_world_player_region_entity(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    owner: OwnerId,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    match func {
        HostFn::PlayersAll => {
            let mut ids: Vec<u32> = core.players.keys().copied().collect();
            ids.sort_unstable();
            let list = plugin.vm.new_table()?;
            let mt = plugin.metatables.player_mt;
            for (idx, pid) in ids.into_iter().enumerate() {
                let h = build_player_handle(&mut plugin.vm, core, mt, pid)?;
                plugin.vm.table_set(list, LuaValue::Int((idx + 1) as i64), h)?;
            }
            Ok(HostAction::Return(vec![LuaValue::Table(list)]))
        }
        HostFn::PlayersGet => {
            let pid = args.first().and_then(|v| v.as_i64()).unwrap_or(0) as u32;
            let h = build_player_handle(&mut plugin.vm, core, plugin.metatables.player_mt, pid)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::PlayersByName => {
            let name = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let Some(pid) = core.find_player_id_by_name(name) else {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            };
            let h = build_player_handle(&mut plugin.vm, core, plugin.metatables.player_mt, pid)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::PlayersCount => Ok(HostAction::Return(vec![LuaValue::Int(
            core.players.len() as i64,
        )])),
        HostFn::PlayerSendMessage => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let text = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            core.send_system(Some(pid), text);
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerTeleport => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let x = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(2).and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
            let z = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let dim = args
                .get(4)
                .map(|v| parse_dimension(&plugin.vm, Some(v)).to_u8())
                .unwrap_or_else(|| core.players.get(&pid).map(|p| p.dimension).unwrap_or(0));
            if let Some(p) = core.players.get_mut(&pid) {
                p.x = x;
                p.y = y;
                p.z = z;
                p.dimension = dim;
            }
            core.reset_player_movement_state(pid, (x, y, z));
            core.emit_teleport(pid, x, y, z, dim);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::PlayerSetGamemode => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let gm = match args.get(1) {
                Some(LuaValue::Int(i)) => (*i as u8).min(3),
                Some(LuaValue::Str(s)) => parse_gamemode(s).unwrap_or(0),
                _ => return Err(LuaError::InvalidApi("set_gamemode expects mode".to_string())),
            };
            if let Some(p) = core.players.get_mut(&pid) {
                p.gamemode = gm;
                p.allow_fly = matches!(gm, 1 | 3);
                p.dirty.mark(PlayerDirty::PERMISSIONS);
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::PlayerHeal => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            if let Some(p) = core.players.get_mut(&pid) {
                let amount = args.get(1).and_then(|v| v.as_f64()).map(|f| f as f32);
                match amount {
                    Some(a) => p.health = (p.health + a).clamp(0.0, p.max_health),
                    None => {
                        p.health = p.max_health;
                        p.hunger = p.max_hunger;
                        p.saturation = 5.0;
                    }
                }
                p.dirty.mark(PlayerDirty::VITALS);
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerDamage => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let amount = args.get(1).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let attacker_id = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as u32;
            Ok(HostAction::ReentrantDamagePlayer {
                victim_id: pid,
                attacker_id,
                amount,
                kx: 0.0,
                kz: 0.0,
            })
        }
        HostFn::PlayerGive => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let (block, base_count, meta_id) = extract_item_spec(&plugin.vm, args.get(1))
                .ok_or_else(|| LuaError::InvalidApi("player:give unknown block/item".to_string()))?;
            let dur_override = args
                .get(1)
                .and_then(|v| v.as_table())
                .and_then(|tid| plugin.vm.get_table(tid))
                .and_then(|t| t.get_str("durability").as_i64())
                .map(|d| d.max(0) as u16);
            let count = args
                .get(2)
                .and_then(|v| v.as_i64())
                .map(|c| c.clamp(1, 64) as u8)
                .unwrap_or(base_count);
            let max_dur = block.max_durability();
            let dur = if max_dur > 0 {
                dur_override.unwrap_or(max_dur).clamp(1, max_dur)
            } else {
                0
            };
            let stack = crate::features::player::ItemStack::with_meta(block, count, dur, meta_id);
            let mut rem = count;
            if let Some(p) = core.players.get_mut(&pid) {
                rem = p.inventory.add_stack(stack);
                p.dirty.mark(PlayerDirty::INVENTORY);
            }
            Ok(HostAction::Return(vec![LuaValue::Int((count - rem) as i64)]))
        }
        HostFn::PlayerTake => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let (block, base_count, meta_id) = extract_item_spec(&plugin.vm, args.get(1))
                .ok_or_else(|| LuaError::InvalidApi("player:take unknown block/item".to_string()))?;
            let count = args
                .get(2)
                .and_then(|v| v.as_i64())
                .map(|c| c.clamp(1, 255) as u32)
                .unwrap_or(base_count as u32);
            let meta_filter = (meta_id > 0).then_some(meta_id);
            let mut taken = 0u32;
            if let Some(p) = core.players.get_mut(&pid) {
                for _ in 0..count {
                    if p.inventory.consume_item_meta(block, meta_filter) {
                        taken += 1;
                    } else {
                        break;
                    }
                }
                if taken > 0 {
                    p.dirty.mark(PlayerDirty::INVENTORY);
                }
            }
            Ok(HostAction::Return(vec![LuaValue::Int(taken as i64)]))
        }
        HostFn::PlayerCountItem => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let (block, _, meta_id) = extract_item_spec(&plugin.vm, args.get(1))
                .ok_or_else(|| LuaError::InvalidApi("player:count_item unknown block/item".to_string()))?;
            let meta_filter = (meta_id > 0).then_some(meta_id);
            let n = core
                .players
                .get(&pid)
                .map(|p| p.inventory.count_item_meta(block, meta_filter))
                .unwrap_or(0);
            Ok(HostAction::Return(vec![LuaValue::Int(n as i64)]))
        }
        HostFn::PlayerClearInventory => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            if let Some(p) = core.players.get_mut(&pid) {
                p.inventory.hotbar = [None; 10];
                p.inventory.main = [None; 27];
                p.inventory.armor = [None; 4];
                p.inventory.offhand = None;
                p.cursor_item = None;
                p.dirty.mark(PlayerDirty::INVENTORY);
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerSetFly => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let allow = args.get(1).map(|v| v.is_truthy()).unwrap_or(false);
            if let Some(p) = core.players.get_mut(&pid) {
                p.allow_fly = allow;
                p.dirty.mark(PlayerDirty::PERMISSIONS);
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerSetGod => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let god = args.get(1).map(|v| v.is_truthy()).unwrap_or(false);
            if let Some(p) = core.players.get_mut(&pid) {
                p.god_mode = god;
                p.dirty.mark(PlayerDirty::PERMISSIONS);
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerKick => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let reason = args
                .get(1)
                .map(|v| v.to_lua_string())
                .unwrap_or_else(|| "Kicked by server script".to_string());
            core.emit(ServerOutgoing::Kick {
                player_id: pid,
                reason,
            });
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerGetTemp => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let key = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let val = plugin
                .player_temp
                .get(&pid)
                .and_then(|m| m.get(&key))
                .cloned();
            let out = match val {
                Some(sv) => store_to_lua(&mut plugin.vm, &sv)?,
                None => LuaValue::Nil,
            };
            Ok(HostAction::Return(vec![out]))
        }
        HostFn::PlayerSetTemp => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let key = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let val = args.get(2).cloned().unwrap_or(LuaValue::Nil);
            if matches!(val, LuaValue::Nil) {
                if let Some(m) = plugin.player_temp.get_mut(&pid) {
                    m.remove(&key);
                }
            } else {
                let sv = lua_to_store(&plugin.vm, &val)?;
                plugin.player_temp.entry(pid).or_default().insert(key, sv);
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::WorldsGetBlock => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let x = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let z = args.get(3).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let blk = core.world.get_block(dim, IVec3::new(x, y, z));
            Ok(HostAction::Return(vec![
                LuaValue::Str(blk.variant_name().to_ascii_lowercase()),
                LuaValue::Int(blk.to_u8() as i64),
            ]))
        }
        HostFn::WorldsSetBlock => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let x = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let z = args.get(3).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let block = parse_block_value(args.get(4))
                .ok_or_else(|| LuaError::InvalidApi("worlds.set_block unknown block".to_string()))?;
            let pos = IVec3::new(x, y, z);
            let changed = core.world.set_block(dim, pos, block);
            if changed {
                core.mark_block_dirty(dim, pos, block, 0);
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(changed)]))
        }
        HostFn::WorldsFill => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let x1 = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y1 = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let z1 = args.get(3).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let x2 = args.get(4).and_then(|v| v.as_i64()).unwrap_or(x1 as i64) as i32;
            let y2 = args.get(5).and_then(|v| v.as_i64()).unwrap_or(y1 as i64) as i32;
            let z2 = args.get(6).and_then(|v| v.as_i64()).unwrap_or(z1 as i64) as i32;
            let block = parse_block_value(args.get(7))
                .ok_or_else(|| LuaError::InvalidApi("worlds.fill unknown block".to_string()))?;
            let (min_x, max_x) = (x1.min(x2), x1.max(x2));
            let (min_y, max_y) = (y1.min(y2).max(0), y1.max(y2).min(63));
            let (min_z, max_z) = (z1.min(z2), z1.max(z2));
            let vol = ((max_x - min_x + 1).max(0) as usize)
                .saturating_mul((max_y - min_y + 1).max(0) as usize)
                .saturating_mul((max_z - min_z + 1).max(0) as usize);
            if vol > MAX_FILL_VOLUME {
                return Err(LuaError::Runtime(format!(
                    "worlds.fill volume {} exceeds limit {}",
                    vol, MAX_FILL_VOLUME
                )));
            }
            let mut count = 0usize;
            for x in min_x..=max_x {
                for y in min_y..=max_y {
                    for z in min_z..=max_z {
                        let pos = IVec3::new(x, y, z);
                        if core.world.set_block(dim, pos, block) {
                            core.mark_block_dirty(dim, pos, block, 0);
                            count += 1;
                        }
                    }
                }
            }
            Ok(HostAction::Return(vec![LuaValue::Int(count as i64)]))
        }
        HostFn::RegionsDefineBox => {
            let id = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("regions.define_box expects id".to_string()))?
                .to_string();
            let dim = parse_dimension(&plugin.vm, args.get(1));
            let a = parse_ivec3(&plugin.vm, args.get(2))?;
            let b = parse_ivec3(&plugin.vm, args.get(3))?;
            let flags = parse_region_flags(&plugin.vm, args.get(4));
            core.api_define_region_box(owner, id, dim, a, b, flags);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::RegionsDefineSphere => {
            let id = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("regions.define_sphere expects id".to_string()))?
                .to_string();
            let dim = parse_dimension(&plugin.vm, args.get(1));
            let center = parse_vec3(&plugin.vm, args.get(2))?;
            let radius = args.get(3).and_then(|v| v.as_f64()).unwrap_or(5.0) as f32;
            let flags = parse_region_flags(&plugin.vm, args.get(4));
            core.api_define_region_sphere(owner, id, dim, center, radius, flags);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::RegionsRemove => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let removed = core.api.regions.remove(id);
            Ok(HostAction::Return(vec![LuaValue::Bool(removed)]))
        }
        HostFn::RegionsAt => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let x = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let ids = core.api.regions.regions_at_point(dim, Vec3::new(x, y, z));
            let tbl = plugin.vm.new_table()?;
            for (i, rid) in ids.into_iter().enumerate() {
                plugin.vm.table_set(tbl, LuaValue::Int((i + 1) as i64), LuaValue::Str(rid))?;
            }
            Ok(HostAction::Return(vec![LuaValue::Table(tbl)]))
        }
        HostFn::RegionsPlayersIn => {
            let rid = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let tbl = plugin.vm.new_table()?;
            let mut idx = 1i64;
            if let Some(region) = core.api.regions.get(rid).cloned() {
                let mut pids: Vec<u32> = core.players.keys().copied().collect();
                pids.sort_unstable();
                let mt = plugin.metatables.player_mt;
                for pid in pids {
                    if let Some(p) = core.players.get(&pid) {
                        if DimensionId::from_u8(p.dimension) == region.dimension
                            && region.shape.contains_point(Vec3::new(p.x, p.y, p.z))
                        {
                            let h = build_player_handle(&mut plugin.vm, core, mt, pid)?;
                            plugin.vm.table_set(tbl, LuaValue::Int(idx), h)?;
                            idx += 1;
                        }
                    }
                }
            }
            Ok(HostAction::Return(vec![LuaValue::Table(tbl)]))
        }
        HostFn::EntitiesSpawnMob => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let kind_name = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("entities.spawn_mob expects mob name".to_string()))?;
            let kind = parse_mob_kind(kind_name)
                .ok_or_else(|| LuaError::InvalidApi(format!("unknown mob kind '{}'", kind_name)))?;
            let x = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(3).and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
            let z = args.get(4).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let mob_id = core.entities.spawn_mob(dim, kind, Vec3::new(x, y, z));
            Ok(HostAction::Return(vec![LuaValue::Int(mob_id as i64)]))
        }
        HostFn::EntitiesSpawnItem => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let block = parse_block_value(args.get(1))
                .ok_or_else(|| LuaError::InvalidApi("entities.spawn_item unknown item".to_string()))?;
            let count = args.get(2).and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 64) as u8;
            let x = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(4).and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
            let z = args.get(5).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let item_id = core.entities.spawn_item(
                dim,
                Vec3::new(x, y, z),
                Vec3::new(0.0, 0.0, 0.0),
                block,
                count,
            );
            Ok(HostAction::Return(vec![LuaValue::Int(item_id as i64)]))
        }
        HostFn::EntitiesClearMobs => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let mgr = core.entities.mob_manager_mut(dim);
            let cleared = mgr.mobs.len();
            mgr.mobs.clear();
            Ok(HostAction::Return(vec![LuaValue::Int(cleared as i64)]))
        }
        HostFn::EntitiesCountMobs => {
            let dim = parse_dimension(&plugin.vm, args.first());
            let count = core.entities.mob_manager(dim).mobs.len();
            Ok(HostAction::Return(vec![LuaValue::Int(count as i64)]))
        }
        _ => unreachable!(),
    }
}

pub(super) fn extract_player_id(vm: &LuaVm, arg: Option<&LuaValue>) -> Result<u32, LuaError> {
    match arg {
        Some(LuaValue::Table(tid)) => vm
            .table_get_str(*tid, "id")
            .as_i64()
            .map(|i| i as u32)
            .ok_or_else(|| LuaError::InvalidApi("invalid player handle".to_string())),
        Some(LuaValue::Int(id)) => Ok(*id as u32),
        _ => Err(LuaError::InvalidApi("expected player handle".to_string())),
    }
}

pub(super) fn parse_dimension(vm: &LuaVm, val: Option<&LuaValue>) -> DimensionId {
    match val {
        Some(LuaValue::Int(n)) => DimensionId::from_u8(*n as u8),
        Some(LuaValue::Str(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "rether" | "nether" | "1" => DimensionId::Rether,
            _ => DimensionId::Overworld,
        },
        Some(LuaValue::Table(tid)) => {
            let dv = vm.table_get_str(*tid, "dimension");
            parse_dimension(vm, Some(&dv))
        }
        _ => DimensionId::Overworld,
    }
}

pub(super) fn extract_item_spec(vm: &LuaVm, val: Option<&LuaValue>) -> Option<(BlockId, u8, u32)> {
    match val? {
        LuaValue::Table(tid) => {
            let tbl = vm.get_table(*tid)?;
            let bv = tbl.get_str("block");
            let bid = tbl.get_str("block_id");
            let block = parse_block_value(if matches!(bv, LuaValue::Nil) {
                Some(&bid)
            } else {
                Some(&bv)
            })?;
            let count = tbl.get_str("count").as_i64().unwrap_or(1).clamp(1, 64) as u8;
            let meta_id = tbl.get_str("meta_id").as_i64().unwrap_or(0).max(0) as u32;
            Some((block, count, meta_id))
        }
        other => parse_block_value(Some(other)).map(|b| (b, 1, 0)),
    }
}

pub(super) fn parse_rgb_color(vm: &LuaVm, val: Option<&LuaValue>) -> Option<[u8; 3]> {
    match val? {
        LuaValue::Table(tid) => {
            let tbl = vm.get_table(*tid)?;
            let r = tbl
                .get_str("r")
                .as_i64()
                .or_else(|| tbl.get(&LuaValue::Int(1)).as_i64())
                .unwrap_or(255)
                .clamp(0, 255) as u8;
            let g = tbl
                .get_str("g")
                .as_i64()
                .or_else(|| tbl.get(&LuaValue::Int(2)).as_i64())
                .unwrap_or(255)
                .clamp(0, 255) as u8;
            let b = tbl
                .get_str("b")
                .as_i64()
                .or_else(|| tbl.get(&LuaValue::Int(3)).as_i64())
                .unwrap_or(255)
                .clamp(0, 255) as u8;
            Some([r, g, b])
        }
        LuaValue::Str(s) => {
            let s = s.trim();
            if let Some(hex) = s.strip_prefix('#') {
                if hex.len() == 6 {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    return Some([r, g, b]);
                }
            }
            match s.to_ascii_lowercase().as_str() {
                "red" => Some([235, 75, 75]),
                "blue" => Some([75, 145, 245]),
                "green" => Some([80, 210, 95]),
                "yellow" | "gold" => Some([245, 200, 65]),
                "purple" | "pink" => Some([195, 90, 235]),
                "aqua" | "cyan" => Some([75, 225, 235]),
                "white" => Some([255, 255, 255]),
                "orange" => Some([245, 145, 55]),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn parse_block_value(val: Option<&LuaValue>) -> Option<BlockId> {
    match val? {
        LuaValue::Int(i) if (0..=255).contains(i) => Some(BlockId::from_u8(*i as u8)),
        LuaValue::Str(s) => {
            let norm = normalize_ident(s);
            if let Ok(num) = norm.parse::<u8>() {
                return Some(BlockId::from_u8(num));
            }
            for &b in &BlockId::VANILLA_ALL {
                if normalize_ident(b.variant_name()) == norm || normalize_ident(b.name_en()) == norm {
                    return Some(b);
                }
            }
            None
        }
        _ => None,
    }
}

fn normalize_ident(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn parse_ivec3(vm: &LuaVm, val: Option<&LuaValue>) -> Result<IVec3, LuaError> {
    let tid = val
        .and_then(|v| v.as_table())
        .ok_or_else(|| LuaError::InvalidApi("expected {x, y, z} table".to_string()))?;
    let tbl = vm
        .get_table(tid)
        .ok_or_else(|| LuaError::InvalidApi("invalid vector table".to_string()))?;
    let x = tbl
        .get_str("x")
        .as_i64()
        .or_else(|| tbl.get(&LuaValue::Int(1)).as_i64())
        .unwrap_or(0) as i32;
    let y = tbl
        .get_str("y")
        .as_i64()
        .or_else(|| tbl.get(&LuaValue::Int(2)).as_i64())
        .unwrap_or(0) as i32;
    let z = tbl
        .get_str("z")
        .as_i64()
        .or_else(|| tbl.get(&LuaValue::Int(3)).as_i64())
        .unwrap_or(0) as i32;
    Ok(IVec3::new(x, y, z))
}

fn parse_vec3(vm: &LuaVm, val: Option<&LuaValue>) -> Result<Vec3, LuaError> {
    let tid = val
        .and_then(|v| v.as_table())
        .ok_or_else(|| LuaError::InvalidApi("expected {x, y, z} table".to_string()))?;
    let tbl = vm
        .get_table(tid)
        .ok_or_else(|| LuaError::InvalidApi("invalid vector table".to_string()))?;
    let x = tbl
        .get_str("x")
        .as_f64()
        .or_else(|| tbl.get(&LuaValue::Int(1)).as_f64())
        .unwrap_or(0.0) as f32;
    let y = tbl
        .get_str("y")
        .as_f64()
        .or_else(|| tbl.get(&LuaValue::Int(2)).as_f64())
        .unwrap_or(0.0) as f32;
    let z = tbl
        .get_str("z")
        .as_f64()
        .or_else(|| tbl.get(&LuaValue::Int(3)).as_f64())
        .unwrap_or(0.0) as f32;
    Ok(Vec3::new(x, y, z))
}

fn parse_region_flags(vm: &LuaVm, val: Option<&LuaValue>) -> RegionFlags {
    let mut flags = RegionFlags::default();
    let Some(tid) = val.and_then(|v| v.as_table()) else {
        return flags;
    };
    let Some(tbl) = vm.get_table(tid) else {
        return flags;
    };
    let opt_bool = |k: &str| match tbl.get_str(k) {
        LuaValue::Bool(b) => Some(b),
        _ => None,
    };
    flags.pvp = opt_bool("pvp");
    flags.build = opt_bool("build");
    flags.break_blocks = opt_bool("break_blocks");
    flags.interact = opt_bool("interact");
    flags.fall_damage = opt_bool("fall_damage");
    flags.hunger = opt_bool("hunger");
    flags
}
