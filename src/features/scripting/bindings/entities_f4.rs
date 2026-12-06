//! Wiązania Lua Fazy F4 dla obiektów encji/NPC (`EntityHandle`) oraz hologramów 3D (`HologramHandle`).
//! Obsługuje tagi, flagi NPC (`no_ai`, `invulnerable`, `name_visible`, `silent`, `persistent`, `humanoid`)
//! i cykl życia zasobów przypisany do `OwnerId` pluginu.

use crate::core::math::Vec3;
use crate::features::net::protocol::{
    MOB_FLAG_HUMANOID_NPC, MOB_FLAG_INVULNERABLE, MOB_FLAG_NAME_VISIBLE, MOB_FLAG_NO_AI,
    MOB_FLAG_PERSISTENT, MOB_FLAG_SILENT,
};
use crate::features::server::api::OwnerId;
use crate::features::server::{parse_mob_kind, ServerCore};
use crate::features::world::DimensionId;

use super::super::host::ScriptPlugin;
use super::super::lua::{LuaError, LuaValue, LuaVm, TableId};
use super::world_f4::parse_world_id;
use super::world_player::parse_vec3;
use super::{HostAction, HostFn};

/// Buduje obiektowy uchwyt encji/NPC (`npc:pos()`, `npc:set_name(...)`, `npc:has_tag(...)`, `npc:remove()`).
pub fn build_entity_handle(
    vm: &mut LuaVm,
    core: &ServerCore,
    entity_mt: TableId,
    mob_id: u32,
) -> Result<LuaValue, LuaError> {
    let Some((dim, mob)) = core.entities.find_mob(mob_id) else {
        return Ok(LuaValue::Nil);
    };
    let t = vm.new_table()?;
    vm.table_set_str(t, "id", LuaValue::Int(mob.id as i64))?;
    vm.table_set_str(
        t,
        "kind",
        LuaValue::Str(mob.kind.name().to_ascii_lowercase()),
    )?;
    vm.table_set_str(t, "dimension", LuaValue::Int(dim.to_u8() as i64))?;
    vm.table_set_str(t, "x", LuaValue::Float(mob.pos.x as f64))?;
    vm.table_set_str(t, "y", LuaValue::Float(mob.pos.y as f64))?;
    vm.table_set_str(t, "z", LuaValue::Float(mob.pos.z as f64))?;
    if let Some(name) = &mob.custom_name {
        vm.table_set_str(t, "custom_name", LuaValue::Str(name.clone()))?;
    }
    vm.set_metatable(t, Some(entity_mt))?;
    Ok(LuaValue::Table(t))
}

/// Buduje obiektowy uchwyt hologramu 3D (`holo:set_lines(...)`, `holo:move(...)`, `holo:remove()`).
pub fn build_hologram_handle(
    vm: &mut LuaVm,
    hologram_mt: TableId,
    holo_id: u32,
) -> Result<LuaValue, LuaError> {
    let t = vm.new_table()?;
    vm.table_set_str(t, "id", LuaValue::Int(holo_id as i64))?;
    vm.set_metatable(t, Some(hologram_mt))?;
    Ok(LuaValue::Table(t))
}

pub(super) fn handle_entities_f4(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    owner: OwnerId,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    let emt = plugin.metatables.entity_mt;
    let hmt = plugin.metatables.hologram_mt;
    match func {
        HostFn::EntitiesSpawnMob => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let dim = core.worlds.world_env(wid).unwrap_or(DimensionId::Overworld);
            let kind_name = args
                .get(1)
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    LuaError::InvalidApi("entities.spawn_mob expects mob kind".to_string())
                })?;
            let (kind, auto_humanoid) = if kind_name.eq_ignore_ascii_case("humanoid")
                || kind_name.eq_ignore_ascii_case("npc")
                || kind_name.eq_ignore_ascii_case("player")
            {
                (crate::features::entities::MobKind::Villager, true)
            } else {
                let k = parse_mob_kind(kind_name).ok_or_else(|| {
                    LuaError::InvalidApi(format!("unknown mob kind '{}'", kind_name))
                })?;
                (k, false)
            };
            let (pos, opts_arg) = if args.get(2).and_then(|v| v.as_table()).is_some() {
                (parse_vec3(&plugin.vm, args.get(2))?, args.get(3))
            } else {
                let x = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get(3).and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
                let z = args.get(4).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                (Vec3::new(x, y, z), args.get(5))
            };
            let mob_id = core.entities.spawn_mob(dim, kind, pos);
            if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                mob.owner_id = Some(owner.0);
                if auto_humanoid {
                    mob.npc_flags |= MOB_FLAG_HUMANOID_NPC | MOB_FLAG_PERSISTENT;
                }
                if let Some(opts_tid) = opts_arg.and_then(|v| v.as_table()) {
                    apply_npc_spawn_opts(&plugin.vm, opts_tid, mob);
                }
            }
            let h = build_entity_handle(&mut plugin.vm, core, emt, mob_id)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::EntitiesGet => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let h = build_entity_handle(&mut plugin.vm, core, emt, mob_id)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::EntitiesByTag => {
            let tag = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("entities.by_tag expects tag string".to_string()))?;
            let mut ids = Vec::new();
            for m in core
                .entities
                .overworld_mobs
                .mobs
                .iter()
                .chain(core.entities.rether_mobs.mobs.iter())
            {
                if m.has_tag(tag) {
                    ids.push(m.id);
                }
            }
            ids.sort_unstable();
            let list = plugin.vm.new_table()?;
            for (idx, id) in ids.into_iter().enumerate() {
                let h = build_entity_handle(&mut plugin.vm, core, emt, id)?;
                plugin.vm.table_set(list, LuaValue::Int((idx + 1) as i64), h)?;
            }
            Ok(HostAction::Return(vec![LuaValue::Table(list)]))
        }
        HostFn::EntitiesSpawnHologram => {
            let wid = parse_world_id(&plugin.vm, core, args.first());
            let env = core.worlds.world_env(wid).unwrap_or(DimensionId::Overworld);
            let pos = parse_vec3(&plugin.vm, args.get(1))?;
            let lines = extract_string_list(&plugin.vm, args.get(2));
            let holo_id = core
                .api
                .holograms
                .spawn(owner, wid, env.to_u8(), pos, lines)
                .map_err(|e| LuaError::Runtime(e.to_string()))?;
            let h = build_hologram_handle(&mut plugin.vm, hmt, holo_id)?;
            Ok(HostAction::Return(vec![h]))
        }
        HostFn::EntityPos => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let Some((_, mob)) = core.entities.find_mob(mob_id) else {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            };
            let pt = plugin.vm.new_table()?;
            plugin.vm.table_set_str(pt, "x", LuaValue::Float(mob.pos.x as f64))?;
            plugin.vm.table_set_str(pt, "y", LuaValue::Float(mob.pos.y as f64))?;
            plugin.vm.table_set_str(pt, "z", LuaValue::Float(mob.pos.z as f64))?;
            Ok(HostAction::Return(vec![LuaValue::Table(pt)]))
        }
        HostFn::EntityTeleport => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let (pos, yaw_opt) = if args.get(1).and_then(|v| v.as_table()).is_some() {
                (parse_vec3(&plugin.vm, args.get(1))?, args.get(2).and_then(|v| v.as_f64()))
            } else {
                let x = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                (Vec3::new(x, y, z), args.get(4).and_then(|v| v.as_f64()))
            };
            let ok = if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                mob.pos = pos;
                mob.vel = Vec3::zero();
                if let Some(y) = yaw_opt {
                    mob.yaw = y as f32;
                }
                true
            } else {
                false
            };
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::EntitySetName => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let name = match args.get(1) {
                None | Some(LuaValue::Nil) => None,
                Some(v) => Some(v.to_lua_string()),
            };
            let visible = args.get(2).map(|v| v.is_truthy()).unwrap_or(name.is_some());
            let ok = if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                mob.custom_name = name;
                mob.set_npc_flag(MOB_FLAG_NAME_VISIBLE, visible);
                true
            } else {
                false
            };
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::EntityHasTag => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let tag = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let has = core
                .entities
                .find_mob(mob_id)
                .is_some_and(|(_, mob)| mob.has_tag(tag));
            Ok(HostAction::Return(vec![LuaValue::Bool(has)]))
        }
        HostFn::EntityAddTag => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let tag = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let ok = if !tag.is_empty() {
                if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                    mob.add_tag(tag);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::EntityRemoveTag => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let tag = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            let ok = if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                mob.remove_tag(tag);
                true
            } else {
                false
            };
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::EntityHealth => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let hp = core
                .entities
                .find_mob(mob_id)
                .map(|(_, mob)| LuaValue::Float(mob.health as f64))
                .unwrap_or(LuaValue::Nil);
            Ok(HostAction::Return(vec![hp]))
        }
        HostFn::EntitySetHealth => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let hp = args.get(1).and_then(|v| v.as_f64()).unwrap_or(20.0).max(0.0) as f32;
            let ok = if let Some((_, mob)) = core.entities.find_mob_mut(mob_id) {
                mob.health = hp;
                if hp > mob.max_health {
                    mob.max_health = hp;
                }
                true
            } else {
                false
            };
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::EntityRemove => {
            let mob_id = extract_id(&plugin.vm, args.first(), "entity")?;
            let removed = core.entities.remove_mob(mob_id);
            Ok(HostAction::Return(vec![LuaValue::Bool(removed)]))
        }
        HostFn::HologramSetLines => {
            let holo_id = extract_id(&plugin.vm, args.first(), "hologram")?;
            let lines = extract_string_list(&plugin.vm, args.get(1));
            let ok = core.api.holograms.set_lines(holo_id, lines);
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::HologramMove => {
            let holo_id = extract_id(&plugin.vm, args.first(), "hologram")?;
            let pos = parse_vec3(&plugin.vm, args.get(1))?;
            let ok = core.api.holograms.move_to(holo_id, pos);
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::HologramRemove => {
            let holo_id = extract_id(&plugin.vm, args.first(), "hologram")?;
            let ok = core.api.holograms.remove(holo_id);
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        _ => unreachable!(),
    }
}

fn apply_npc_spawn_opts(vm: &LuaVm, opts_tid: TableId, mob: &mut crate::features::entities::Mob) {
    let Some(tbl) = vm.get_table(opts_tid) else {
        return;
    };
    let name_val = tbl.get_str("custom_name");
    let alt_name = tbl.get_str("name");
    let custom_name = match (name_val, alt_name) {
        (LuaValue::Str(s), _) | (_, LuaValue::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    };
    let has_custom_name = custom_name.is_some();
    if let Some(n) = custom_name {
        mob.custom_name = Some(n);
    }
    if tbl.get_str("no_ai").is_truthy() {
        mob.npc_flags |= MOB_FLAG_NO_AI | MOB_FLAG_PERSISTENT;
    }
    if tbl.get_str("invulnerable").is_truthy() {
        mob.npc_flags |= MOB_FLAG_INVULNERABLE;
    }
    let name_vis = match tbl.get_str("name_visible") {
        LuaValue::Bool(b) => b,
        _ => has_custom_name,
    };
    mob.set_npc_flag(MOB_FLAG_NAME_VISIBLE, name_vis);
    if tbl.get_str("silent").is_truthy() {
        mob.npc_flags |= MOB_FLAG_SILENT;
    }
    if tbl.get_str("persistent").is_truthy() {
        mob.npc_flags |= MOB_FLAG_PERSISTENT;
    }
    if tbl.get_str("humanoid").is_truthy() {
        mob.npc_flags |= MOB_FLAG_HUMANOID_NPC | MOB_FLAG_PERSISTENT;
    }
    if let Some(hp) = tbl
        .get_str("max_health")
        .as_f64()
        .or_else(|| tbl.get_str("health").as_f64())
    {
        let h = (hp as f32).max(1.0);
        mob.max_health = h;
        mob.health = h;
    }
    if let Some(yaw) = tbl.get_str("yaw").as_f64() {
        mob.yaw = yaw as f32;
    }
    if let Some(tags_tid) = tbl.get_str("tags").as_table() {
        if let Some(tags_tbl) = vm.get_table(tags_tid) {
            for i in 1..=tags_tbl.raw_len() {
                if let LuaValue::Str(s) = tags_tbl.get(&LuaValue::Int(i as i64)) {
                    mob.add_tag(s);
                }
            }
        }
    }
}

fn extract_id(vm: &LuaVm, arg: Option<&LuaValue>, kind: &str) -> Result<u32, LuaError> {
    match arg {
        Some(LuaValue::Table(tid)) => vm
            .table_get_str(*tid, "id")
            .as_i64()
            .map(|i| i as u32)
            .ok_or_else(|| LuaError::InvalidApi(format!("invalid {kind} handle"))),
        Some(LuaValue::Int(id)) => Ok(*id as u32),
        _ => Err(LuaError::InvalidApi(format!("expected {kind} handle"))),
    }
}

fn extract_string_list(vm: &LuaVm, val: Option<&LuaValue>) -> Vec<String> {
    match val {
        Some(LuaValue::Table(tid)) => {
            let mut out = Vec::new();
            if let Some(tbl) = vm.get_table(*tid) {
                for i in 1..=tbl.raw_len() {
                    let v = tbl.get(&LuaValue::Int(i as i64));
                    if !matches!(v, LuaValue::Nil) {
                        out.push(v.to_lua_string());
                    }
                }
            }
            out
        }
        Some(LuaValue::Str(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}
