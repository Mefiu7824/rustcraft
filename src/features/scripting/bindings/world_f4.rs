//! Wiązania Lua Fazy F4 dla wieloświatów (`worlds.*`), reguł per-świat (`WorldRules`),
//! schematów `RCSCHEM1`, snapshotów regionów oraz zaawansowanych operacji na blokach/skrzyniach.

use crate::core::math::IVec3;
use crate::features::physics::traverse_voxels;
use crate::features::player::ItemStack;
use crate::features::server::api::OwnerId;
use crate::features::server::{
    ServerCore, WorldPersistence, WorldRuleValue, WORLD_ID_OVERWORLD, WORLD_ID_RETHER,
};
use crate::features::world::{ChestData, DimensionId, SchematicRotation, WorldGeneratorType};

use super::super::host::ScriptPlugin;
use super::super::lua::{LuaError, LuaValue, LuaVm, TableId};
use super::world_player::{extract_item_spec, parse_block_value, parse_ivec3, parse_vec3};
use super::{HostAction, HostFn};

const MAX_REPLACE_VOLUME: usize = 16_384;

/// Buduje pełny uchwyt świata (`WorldHandle`) dla `world_id` (0=overworld, 1=rether, >=2=dynamiczny).
pub fn build_world_handle_by_id(
    vm: &mut LuaVm,
    core: &ServerCore,
    world_mt: TableId,
    world_id: u16,
) -> Result<LuaValue, LuaError> {
    let Some(env) = core.worlds.world_env(world_id) else {
        return Ok(LuaValue::Nil);
    };
    let t = vm.new_table()?;
    vm.table_set_str(t, "id", LuaValue::Int(world_id as i64))?;
    vm.table_set_str(t, "dimension", LuaValue::Int(env.to_u8() as i64))?;
    vm.table_set_str(t, "name", LuaValue::Str(core.worlds.world_name(world_id)))?;
    vm.set_metatable(t, Some(world_mt))?;
    Ok(LuaValue::Table(t))
}

/// Rozwiązuje uchwyt świata, nazwę (`"overworld"`, `"skyblock_1"`) lub identyfikator liczbowy na `world_id`.
pub fn parse_world_id(vm: &LuaVm, core: &ServerCore, val: Option<&LuaValue>) -> u16 {
    match val {
        Some(LuaValue::Table(tid)) => {
            if let Some(id) = vm.table_get_str(*tid, "id").as_i64() {
                let wid = id.max(0) as u16;
                if wid <= 1 || core.worlds.get(wid).is_some() {
                    return wid;
                }
            }
            if let LuaValue::Str(name) = vm.table_get_str(*tid, "name") {
                if let Some(wid) = core.worlds.resolve_id(&name) {
                    return wid;
                }
            }
            if let Some(dim) = vm.table_get_str(*tid, "dimension").as_i64() {
                return u16::from(DimensionId::from_u8(dim as u8).to_u8());
            }
            WORLD_ID_OVERWORLD
        }
        Some(LuaValue::Int(n)) => {
            let wid = (*n).max(0) as u16;
            if wid <= 1 || core.worlds.get(wid).is_some() {
                wid
            } else {
                WORLD_ID_OVERWORLD
            }
        }
        Some(LuaValue::Str(s)) => core.worlds.resolve_id(s).unwrap_or(WORLD_ID_OVERWORLD),
        _ => WORLD_ID_OVERWORLD,
    }
}

pub(super) fn handle_world_f4(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    owner: OwnerId,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    let wmt = plugin.metatables.world_mt;
    match func {
        HostFn::WorldsMain => {
            let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, WORLD_ID_OVERWORLD)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::WorldsRether => {
            let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, WORLD_ID_RETHER)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::WorldsCreate => {
            let name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("worlds.create expects world name".to_string()))?
                .to_string();
            let (gen, env, seed) = parse_create_world_opts(&plugin.vm, args.get(1), core.config.level_seed);
            let wid = core
                .worlds
                .create_world(owner, name, env, gen, seed, WorldPersistence::MemoryOnly)
                .map_err(LuaError::Runtime)?;
            let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, wid)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::WorldsCloneTemplate => {
            let tpl = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    LuaError::InvalidApi("worlds.clone_template expects template name".to_string())
                })?
                .to_string();
            let inst = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    LuaError::InvalidApi("worlds.clone_template expects instance name".to_string())
                })?
                .to_string();
            let wid = core
                .worlds
                .clone_template(owner, &tpl, inst, &core.world)
                .map_err(LuaError::Runtime)?;
            let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, wid)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::WorldsGet => {
            let wid_opt = match args.first() {
                Some(LuaValue::Str(s)) => core.worlds.resolve_id(s),
                Some(LuaValue::Int(n)) => {
                    let id = (*n).max(0) as u16;
                    core.worlds.world_env(id).map(|_| id)
                }
                Some(LuaValue::Table(tid)) => plugin
                    .vm
                    .table_get_str(*tid, "id")
                    .as_i64()
                    .map(|i| i.max(0) as u16)
                    .filter(|&id| core.worlds.world_env(id).is_some()),
                _ => None,
            };
            let Some(wid) = wid_opt else {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            };
            let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, wid)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::WorldsDestroy => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let destroyed = core.destroy_script_world(wid);
            Ok(HostAction::Return(vec![LuaValue::Bool(destroyed)]))
        }
        HostFn::WorldsList => {
            let list = plugin.vm.new_table()?;
            let worlds = core.worlds.list_worlds();
            for (idx, (wid, _, _)) in worlds.into_iter().enumerate() {
                let h = build_world_handle_by_id(&mut plugin.vm, core, wmt, wid)?;
                plugin.vm.table_set(list, LuaValue::Int((idx + 1) as i64), h)?;
            }
            Ok(HostAction::Return(vec![LuaValue::Table(list)]))
        }
        HostFn::WorldReplace => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let (a, b, from_arg, to_arg) = if args.get(1).and_then(|v| v.as_table()).is_some() {
                (
                    parse_ivec3(&plugin.vm, args.get(1))?,
                    parse_ivec3(&plugin.vm, args.get(2))?,
                    args.get(3),
                    args.get(4),
                )
            } else {
                let x1 = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let y1 = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let z1 = args.get(3).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let x2 = args.get(4).and_then(|v| v.as_i64()).unwrap_or(x1 as i64) as i32;
                let y2 = args.get(5).and_then(|v| v.as_i64()).unwrap_or(y1 as i64) as i32;
                let z2 = args.get(6).and_then(|v| v.as_i64()).unwrap_or(z1 as i64) as i32;
                (IVec3::new(x1, y1, z1), IVec3::new(x2, y2, z2), args.get(7), args.get(8))
            };
            let from = parse_block_value(from_arg)
                .ok_or_else(|| LuaError::InvalidApi("world:replace unknown source block".to_string()))?;
            let to = parse_block_value(to_arg)
                .ok_or_else(|| LuaError::InvalidApi("world:replace unknown target block".to_string()))?;
            let count = core
                .replace_in_world(wid, a, b, from, to, MAX_REPLACE_VOLUME)
                .map_err(|e| LuaError::Runtime(e.to_string()))?;
            Ok(HostAction::Return(vec![LuaValue::Int(count as i64)]))
        }
        HostFn::WorldSetRule => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let rule_name = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("world:set_rule expects rule name".to_string()))?;
            let val = match args.get(2) {
                Some(LuaValue::Bool(b)) => WorldRuleValue::Bool(*b),
                Some(LuaValue::Int(i)) => WorldRuleValue::Float(*i as f32),
                Some(LuaValue::Float(f)) => WorldRuleValue::Float(*f as f32),
                _ => {
                    return Err(LuaError::InvalidApi(
                        "world:set_rule expects boolean or numeric value".to_string(),
                    ))
                }
            };
            let ok = core
                .worlds
                .rules_mut(wid)
                .is_some_and(|r| r.set_rule(rule_name, val));
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::WorldGetRule => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let rule_name = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let out = match core.worlds.rules(wid).get_rule(rule_name) {
                Some(WorldRuleValue::Bool(b)) => LuaValue::Bool(b),
                Some(WorldRuleValue::Float(f)) => LuaValue::Float(f as f64),
                None => LuaValue::Nil,
            };
            Ok(HostAction::Return(vec![out]))
        }
        HostFn::WorldSetTime => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let t = args.get(1).and_then(|v| v.as_f64()).unwrap_or(120.0) as f32;
            if wid <= 1 {
                core.time_of_day = t;
            } else if let Some(dw) = core.worlds.get_mut(wid) {
                dw.time_of_day = t;
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::WorldLockTime => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let locked = args.get(1).map(|v| v.is_truthy()).unwrap_or(true);
            core.worlds.set_time_locked(wid, locked);
            Ok(HostAction::Return(vec![LuaValue::Bool(locked)]))
        }
        HostFn::WorldSaveSchematic => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let name = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    LuaError::InvalidApi("world:save_schematic expects schematic name".to_string())
                })?
                .to_string();
            let a = parse_ivec3(&plugin.vm, args.get(2))?;
            let b = parse_ivec3(&plugin.vm, args.get(3))?;
            let markers = parse_markers_arg(&plugin.vm, args.get(4));
            let schem = core
                .capture_schematic(wid, a, b, markers)
                .map_err(LuaError::Runtime)?;
            let volume = schem.volume();
            core.worlds.register_schematic(name, schem);
            Ok(HostAction::Return(vec![LuaValue::Int(volume as i64)]))
        }
        HostFn::WorldPasteSchematic => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let name = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    LuaError::InvalidApi("world:paste_schematic expects schematic name".to_string())
                })?
                .to_string();
            let origin = parse_ivec3(&plugin.vm, args.get(2))?;
            let (rot, ignore_air) = parse_paste_opts(&plugin.vm, args.get(3));
            let schem = core
                .worlds
                .get_or_load_schematic(&name)
                .map_err(LuaError::Runtime)?;
            let res = core
                .paste_schematic(wid, &schem, origin, rot, ignore_air)
                .map_err(LuaError::Runtime)?;
            let out = plugin.vm.new_table()?;
            plugin
                .vm
                .table_set_str(out, "blocks_placed", LuaValue::Int(res.blocks_placed as i64))?;
            let markers_tbl = plugin.vm.new_table()?;
            for (mname, mpos) in res.markers {
                let pt = plugin.vm.new_table()?;
                plugin.vm.table_set_str(pt, "x", LuaValue::Int(mpos.x as i64))?;
                plugin.vm.table_set_str(pt, "y", LuaValue::Int(mpos.y as i64))?;
                plugin.vm.table_set_str(pt, "z", LuaValue::Int(mpos.z as i64))?;
                plugin.vm.table_set_str(markers_tbl, &mname, LuaValue::Table(pt))?;
            }
            plugin
                .vm
                .table_set_str(out, "markers", LuaValue::Table(markers_tbl))?;
            Ok(HostAction::Return(vec![LuaValue::Table(out)]))
        }
        HostFn::WorldSnapshot => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let a = parse_ivec3(&plugin.vm, args.get(1))?;
            let b = parse_ivec3(&plugin.vm, args.get(2))?;
            let snap_id = core
                .snapshot_region(owner, wid, a, b)
                .map_err(LuaError::Runtime)?;
            Ok(HostAction::Return(vec![LuaValue::Int(snap_id as i64)]))
        }
        HostFn::WorldRestoreSnapshot => {
            let snap_id = args
                .get(1)
                .or_else(|| args.first())
                .and_then(|v| v.as_i64())
                .ok_or_else(|| {
                    LuaError::InvalidApi("world:restore_snapshot expects snapshot id".to_string())
                })? as u32;
            let res = core.restore_snapshot(snap_id).map_err(LuaError::Runtime)?;
            Ok(HostAction::Return(vec![LuaValue::Int(
                res.blocks_placed as i64,
            )]))
        }
        HostFn::WorldSetChestSlot => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let env = core.worlds.world_env(wid).unwrap_or(DimensionId::Overworld);
            let pos = parse_ivec3(&plugin.vm, args.get(1))?;
            let slot = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 26) as usize;
            let item = match args.get(3) {
                None | Some(LuaValue::Nil) => None,
                other => {
                    let (blk, count, meta_id) = extract_item_spec(&plugin.vm, other).ok_or_else(
                        || LuaError::InvalidApi("world:set_chest_slot unknown item".to_string()),
                    )?;
                    let dur = blk.max_durability();
                    Some(ItemStack::with_meta(blk, count, dur, meta_id))
                }
            };
            let chest = core
                .sim
                .chests
                .entry((env, pos))
                .or_insert_with(ChestData::new);
            chest.items[slot] = item;
            core.sim.bump_container_rev(env, pos);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::WorldClearChest => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let env = core.worlds.world_env(wid).unwrap_or(DimensionId::Overworld);
            let pos = parse_ivec3(&plugin.vm, args.get(1))?;
            let chest = core
                .sim
                .chests
                .entry((env, pos))
                .or_insert_with(ChestData::new);
            chest.items = [None; 27];
            core.sim.bump_container_rev(env, pos);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::WorldStrikeLightning => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let pos = parse_vec3(&plugin.vm, args.get(1))?;
            core.strike_lightning_in_world(wid, pos);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::WorldExplode => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let center = parse_ivec3(&plugin.vm, args.get(1))?;
            let radius = args.get(2).and_then(|v| v.as_f64()).unwrap_or(3.5) as f32;
            core.explode_in_world(wid, center, radius);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::WorldRaycast => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let origin = parse_vec3(&plugin.vm, args.get(1))?;
            let dir = parse_vec3(&plugin.vm, args.get(2))?.normalized();
            let max_dist = args.get(3).and_then(|v| v.as_f64()).unwrap_or(32.0).clamp(0.1, 128.0) as f32;
            if dir.length_sq() < 1e-8 {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            }
            let hit = traverse_voxels(origin, dir, max_dist, |pos, normal, dist| {
                let blk = core.get_block_in_world(wid, pos);
                blk.is_targetable().then_some((pos, normal, dist, blk))
            });
            let Some((pos, normal, dist, blk)) = hit else {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            };
            let out = plugin.vm.new_table()?;
            let pt = plugin.vm.new_table()?;
            plugin.vm.table_set_str(pt, "x", LuaValue::Int(pos.x as i64))?;
            plugin.vm.table_set_str(pt, "y", LuaValue::Int(pos.y as i64))?;
            plugin.vm.table_set_str(pt, "z", LuaValue::Int(pos.z as i64))?;
            plugin.vm.table_set_str(out, "pos", LuaValue::Table(pt))?;
            let nt = plugin.vm.new_table()?;
            plugin.vm.table_set_str(nt, "x", LuaValue::Int(normal.x as i64))?;
            plugin.vm.table_set_str(nt, "y", LuaValue::Int(normal.y as i64))?;
            plugin.vm.table_set_str(nt, "z", LuaValue::Int(normal.z as i64))?;
            plugin.vm.table_set_str(out, "normal", LuaValue::Table(nt))?;
            plugin.vm.table_set_str(out, "distance", LuaValue::Float(dist as f64))?;
            plugin
                .vm
                .table_set_str(out, "block", LuaValue::Str(blk.variant_name().to_ascii_lowercase()))?;
            Ok(HostAction::Return(vec![LuaValue::Table(out)]))
        }
        _ => unreachable!(),
    }
}

fn parse_create_world_opts(
    vm: &LuaVm,
    val: Option<&LuaValue>,
    default_seed: u32,
) -> (WorldGeneratorType, DimensionId, u32) {
    let mut gen = WorldGeneratorType::Void;
    let mut env = DimensionId::Overworld;
    let mut seed = default_seed;
    let Some(tbl) = val.and_then(|v| v.as_table()).and_then(|id| vm.get_table(id)) else {
        return (gen, env, seed);
    };
    if let LuaValue::Str(s) = tbl.get_str("generator") {
        gen = match s.trim().to_ascii_lowercase().as_str() {
            "superflat" | "flat" => WorldGeneratorType::Superflat,
            "default" | "normal" => WorldGeneratorType::Default,
            _ => WorldGeneratorType::Void,
        };
    }
    if let LuaValue::Str(s) = tbl.get_str("env") {
        env = match s.trim().to_ascii_lowercase().as_str() {
            "rether" | "nether" => DimensionId::Rether,
            _ => DimensionId::Overworld,
        };
    }
    if let Some(s) = tbl.get_str("seed").as_i64() {
        seed = s as u32;
    }
    (gen, env, seed)
}

fn parse_markers_arg(vm: &LuaVm, val: Option<&LuaValue>) -> Vec<(String, IVec3)> {
    let mut out = Vec::new();
    let Some(tid) = val.and_then(|v| v.as_table()) else {
        return out;
    };
    let Some(tbl) = vm.get_table(tid) else {
        return out;
    };
    for (k, v) in &tbl.entries {
        if let LuaValue::Str(name) = k {
            if let Ok(pos) = parse_ivec3(vm, Some(v)) {
                out.push((name.clone(), pos));
            }
        }
    }
    out
}

fn parse_paste_opts(vm: &LuaVm, val: Option<&LuaValue>) -> (SchematicRotation, bool) {
    let Some(tbl) = val.and_then(|v| v.as_table()).and_then(|id| vm.get_table(id)) else {
        return (SchematicRotation::Deg0, false);
    };
    let rot = match tbl.get_str("rotation").as_i64().unwrap_or(0) {
        90 | 1 => SchematicRotation::Deg90,
        180 | 2 => SchematicRotation::Deg180,
        270 | 3 => SchematicRotation::Deg270,
        _ => SchematicRotation::Deg0,
    };
    let ignore_air = tbl.get_str("ignore_air").is_truthy();
    (rot, ignore_air)
}
