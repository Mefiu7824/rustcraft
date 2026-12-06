//! Wiązania domenowe Lua dla `events`, `commands`, `task`, `store`, `server` oraz sandboxowego `require`,
//! a także dwukierunkowe mapowanie `ServerEvent <-> LuaTable` z obsługą mutacji i anulowania.

use std::sync::Arc;

use crate::core::math::Vec3;
use crate::features::net::protocol::ServerPacket;
use crate::features::server::api::{
    EventKind, EventPriority, ListenerHandle, OwnerId, ScriptCommandDef, ServerEvent,
};
use crate::features::server::{PermissionLevel, ServerCore, ServerOutgoing};
use crate::features::world::DimensionId;

use super::super::host::{dispatch_lua_command, dispatch_lua_listener, ScriptPlugin};
use super::super::lua::{LuaError, LuaValue, LuaVm, TableId};
use super::super::scheduler::{ScriptScheduler, TaskHandle, WaitCondition};
use super::super::store::{lua_to_store, store_to_lua, ScriptStore};
use super::{
    build_entity_handle, build_player_handle, build_world_handle, build_world_handle_by_id,
    make_store_bucket, HostAction, HostFn, HostMetatables,
};

/// Mapuje czytelną nazwę zdarzenia Lua (`"block.break"`, `"player.chat"`) na `EventKind`.
pub fn event_name_to_kind(name: &str) -> Option<EventKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "server.tick" => Some(EventKind::ServerTick),
        "player.join" => Some(EventKind::PlayerJoin),
        "player.quit" => Some(EventKind::PlayerQuit),
        "player.chat" => Some(EventKind::PlayerChat),
        "player.command" => Some(EventKind::PlayerCommand),
        "player.move_block" => Some(EventKind::PlayerMoveBlock),
        "player.region_enter" => Some(EventKind::PlayerRegionEnter),
        "player.region_leave" => Some(EventKind::PlayerRegionLeave),
        "player.damage" => Some(EventKind::PlayerDamage),
        "player.death" => Some(EventKind::PlayerDeath),
        "player.respawn" => Some(EventKind::PlayerRespawn),
        "block.break" => Some(EventKind::BlockBreak),
        "block.place" => Some(EventKind::BlockPlace),
        "block.interact" => Some(EventKind::BlockInteract),
        "entity.spawn" => Some(EventKind::EntitySpawn),
        "entity.interact" => Some(EventKind::EntityInteract),
        "entity.damage" => Some(EventKind::EntityDamage),
        "entity.death" => Some(EventKind::EntityDeath),
        "item.use" => Some(EventKind::ItemUse),
        "ui.modal_click" | "ui.modal_close" => Some(EventKind::ScriptModalAction),
        "custom" => Some(EventKind::Custom),
        _ => None,
    }
}

/// Zwraca kanoniczną nazwę zdarzenia w API Lua.
pub fn event_kind_to_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::ServerTick => "server.tick",
        EventKind::PlayerJoin => "player.join",
        EventKind::PlayerQuit => "player.quit",
        EventKind::PlayerChat => "player.chat",
        EventKind::PlayerCommand => "player.command",
        EventKind::PlayerMoveBlock => "player.move_block",
        EventKind::PlayerRegionEnter => "player.region_enter",
        EventKind::PlayerRegionLeave => "player.region_leave",
        EventKind::PlayerDamage => "player.damage",
        EventKind::PlayerDeath => "player.death",
        EventKind::PlayerRespawn => "player.respawn",
        EventKind::BlockBreak => "block.break",
        EventKind::BlockPlace => "block.place",
        EventKind::BlockInteract => "block.interact",
        EventKind::EntitySpawn => "entity.spawn",
        EventKind::EntityInteract => "entity.interact",
        EventKind::EntityDamage => "entity.damage",
        EventKind::EntityDeath => "entity.death",
        EventKind::ItemUse => "item.use",
        EventKind::ScriptModalAction => "ui.modal_click",
        EventKind::Custom => "custom",
    }
}

/// Buduje tabelę Lua reprezentującą `ServerEvent` (gotową do odczytu i mutacji w listenerze).
pub fn event_to_lua_table(
    vm: &mut LuaVm,
    core: &ServerCore,
    mts: HostMetatables,
    ev: &ServerEvent,
) -> Result<TableId, LuaError> {
    let t = vm.new_table()?;
    let kind_name = match ev {
        ServerEvent::ScriptModalAction(e) if e.action_kind == 1 => "ui.modal_close",
        _ => event_kind_to_name(ev.kind()),
    };
    vm.table_set_str(t, "kind", LuaValue::Str(kind_name.to_string()))?;
    vm.table_set_str(t, "cancelled", LuaValue::Bool(ev.is_cancelled()))?;

    match ev {
        ServerEvent::ServerTick(e) => {
            vm.table_set_str(t, "tick", LuaValue::Int(e.tick as i64))?;
            vm.table_set_str(t, "dt", LuaValue::Float(e.dt as f64))?;
        }
        ServerEvent::PlayerJoin(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "nickname", LuaValue::Str(e.nickname.clone()))?;
            if let Some(m) = &e.join_message {
                vm.table_set_str(t, "join_message", LuaValue::Str(m.clone()))?;
            }
        }
        ServerEvent::PlayerQuit(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "nickname", LuaValue::Str(e.nickname.clone()))?;
            if let Some(m) = &e.quit_message {
                vm.table_set_str(t, "quit_message", LuaValue::Str(m.clone()))?;
            }
        }
        ServerEvent::PlayerChat(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "sender", LuaValue::Str(e.sender.clone()))?;
            vm.table_set_str(t, "message", LuaValue::Str(e.message.clone()))?;
        }
        ServerEvent::PlayerCommand(e) => {
            if let Some(id) = e.sender_id {
                vm.table_set_str(t, "sender_id", LuaValue::Int(id as i64))?;
            }
            vm.table_set_str(t, "command", LuaValue::Str(e.command.clone()))?;
            vm.table_set_str(t, "raw", LuaValue::Str(e.raw.clone()))?;
            let args_tbl = vm.new_table()?;
            for (i, a) in e.args.iter().enumerate() {
                vm.table_set(args_tbl, LuaValue::Int((i + 1) as i64), LuaValue::Str(a.clone()))?;
            }
            vm.table_set_str(t, "args", LuaValue::Table(args_tbl))?;
        }
        ServerEvent::PlayerMoveBlock(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_ivec3(vm, t, "from", e.from.x, e.from.y, e.from.z)?;
            set_ivec3(vm, t, "to", e.to.x, e.to.y, e.to.z)?;
        }
        ServerEvent::PlayerRegionEnter(e) | ServerEvent::PlayerRegionLeave(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "region_id", LuaValue::Str(e.region_id.clone()))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_vec3(vm, t, "pos", e.pos)?;
        }
        ServerEvent::PlayerDamage(e) => {
            vm.table_set_str(t, "victim_id", LuaValue::Int(e.victim_id as i64))?;
            if let Some(a) = e.attacker_id {
                vm.table_set_str(t, "attacker_id", LuaValue::Int(a as i64))?;
            }
            vm.table_set_str(t, "damage", LuaValue::Float(e.damage as f64))?;
            vm.table_set_str(t, "knockback_x", LuaValue::Float(e.knockback_x as f64))?;
            vm.table_set_str(t, "knockback_z", LuaValue::Float(e.knockback_z as f64))?;
            vm.table_set_str(t, "cause", LuaValue::Str(format!("{:?}", e.cause)))?;
        }
        ServerEvent::PlayerDeath(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "cause", LuaValue::Str(format!("{:?}", e.cause)))?;
            if let Some(k) = &e.killer {
                vm.table_set_str(t, "killer", LuaValue::Str(k.clone()))?;
            }
            vm.table_set_str(t, "keep_inventory", LuaValue::Bool(e.keep_inventory))?;
            if let Some(m) = &e.death_message {
                vm.table_set_str(t, "death_message", LuaValue::Str(m.clone()))?;
            }
        }
        ServerEvent::PlayerRespawn(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_vec3(vm, t, "pos", e.pos)?;
        }
        ServerEvent::BlockBreak(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_ivec3(vm, t, "pos", e.pos.x, e.pos.y, e.pos.z)?;
            vm.table_set_str(t, "block", LuaValue::Str(e.block.variant_name().to_ascii_lowercase()))?;
            vm.table_set_str(t, "block_id", LuaValue::Int(e.block.to_u8() as i64))?;
            vm.table_set_str(t, "drop_items", LuaValue::Bool(e.drop_items))?;
        }
        ServerEvent::BlockPlace(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_ivec3(vm, t, "pos", e.pos.x, e.pos.y, e.pos.z)?;
            vm.table_set_str(
                t,
                "prev_block",
                LuaValue::Str(e.prev_block.variant_name().to_ascii_lowercase()),
            )?;
            vm.table_set_str(
                t,
                "new_block",
                LuaValue::Str(e.new_block.variant_name().to_ascii_lowercase()),
            )?;
            vm.table_set_str(t, "block_id", LuaValue::Int(e.new_block.to_u8() as i64))?;
        }
        ServerEvent::BlockInteract(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_ivec3(vm, t, "pos", e.pos.x, e.pos.y, e.pos.z)?;
            vm.table_set_str(t, "block", LuaValue::Str(e.block.variant_name().to_ascii_lowercase()))?;
            vm.table_set_str(t, "cancel_vanilla", LuaValue::Bool(e.cancel_vanilla))?;
        }
        ServerEvent::EntitySpawn(e) => {
            if let Some(pid) = e.spawner_player_id {
                vm.table_set_str(t, "spawner_player_id", LuaValue::Int(pid as i64))?;
            }
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            vm.table_set_str(t, "kind", LuaValue::Str(e.kind.name().to_ascii_lowercase()))?;
            set_vec3(vm, t, "pos", e.pos)?;
        }
        ServerEvent::EntityInteract(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "entity_id", LuaValue::Int(e.entity_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            vm.table_set_str(t, "mob_kind", LuaValue::Str(e.kind.name().to_ascii_lowercase()))?;
        }
        ServerEvent::EntityDamage(e) => {
            vm.table_set_str(t, "entity_id", LuaValue::Int(e.entity_id as i64))?;
            if let Some(a) = e.attacker_player_id {
                vm.table_set_str(t, "attacker_player_id", LuaValue::Int(a as i64))?;
            }
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            vm.table_set_str(t, "damage", LuaValue::Float(e.damage as f64))?;
        }
        ServerEvent::EntityDeath(e) => {
            vm.table_set_str(t, "entity_id", LuaValue::Int(e.entity_id as i64))?;
            if let Some(k) = e.killer_player_id {
                vm.table_set_str(t, "killer_player_id", LuaValue::Int(k as i64))?;
            }
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            set_vec3(vm, t, "pos", e.pos)?;
        }
        ServerEvent::ItemUse(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "dimension", LuaValue::Int(e.dimension.to_u8() as i64))?;
            vm.table_set_str(
                t,
                "block",
                LuaValue::Str(e.block.variant_name().to_ascii_lowercase()),
            )?;
            vm.table_set_str(t, "block_id", LuaValue::Int(e.block.to_u8() as i64))?;
            vm.table_set_str(t, "meta_id", LuaValue::Int(e.meta_id as i64))?;
            if let Some(tag) = &e.tag {
                vm.table_set_str(t, "tag", LuaValue::Str(tag.clone()))?;
            }
            if let Some(tb) = e.target_block {
                set_ivec3(vm, t, "target_block", tb.x, tb.y, tb.z)?;
            }
        }
        ServerEvent::ScriptModalAction(e) => {
            vm.table_set_str(t, "player_id", LuaValue::Int(e.player_id as i64))?;
            vm.table_set_str(t, "modal_id", LuaValue::Str(e.modal_id.clone()))?;
            vm.table_set_str(
                t,
                "action",
                LuaValue::Str(if e.action_kind == 1 { "close" } else { "click" }.to_string()),
            )?;
            vm.table_set_str(t, "index", LuaValue::Int(e.index as i64))?;
            vm.table_set_str(t, "slot", LuaValue::Int(e.index as i64))?;
            vm.table_set_str(t, "button", LuaValue::Int(e.button as i64))?;
            if let Some(cid) = &e.choice_id {
                vm.table_set_str(t, "choice", LuaValue::Str(cid.clone()))?;
            }
            if let Some(blk) = e.slot_block {
                vm.table_set_str(
                    t,
                    "block",
                    LuaValue::Str(blk.variant_name().to_ascii_lowercase()),
                )?;
                vm.table_set_str(t, "block_id", LuaValue::Int(blk.to_u8() as i64))?;
            }
            vm.table_set_str(t, "meta_id", LuaValue::Int(e.slot_meta_id as i64))?;
        }
        ServerEvent::Custom(e) => {
            vm.table_set_str(t, "name", LuaValue::Str(e.name.clone()))?;
            vm.table_set_str(t, "payload", LuaValue::Str(e.payload.clone()))?;
        }
    }
    let attach_player_id = match ev {
        ServerEvent::PlayerJoin(e) => Some(e.player_id),
        ServerEvent::PlayerQuit(e) => Some(e.player_id),
        ServerEvent::PlayerChat(e) => Some(e.player_id),
        ServerEvent::PlayerCommand(e) => e.sender_id,
        ServerEvent::PlayerMoveBlock(e) => Some(e.player_id),
        ServerEvent::PlayerRegionEnter(e) | ServerEvent::PlayerRegionLeave(e) => Some(e.player_id),
        ServerEvent::PlayerDamage(e) => Some(e.victim_id),
        ServerEvent::PlayerDeath(e) => Some(e.player_id),
        ServerEvent::PlayerRespawn(e) => Some(e.player_id),
        ServerEvent::BlockBreak(e) => Some(e.player_id),
        ServerEvent::BlockPlace(e) => Some(e.player_id),
        ServerEvent::BlockInteract(e) => Some(e.player_id),
        ServerEvent::EntitySpawn(e) => e.spawner_player_id,
        ServerEvent::EntityInteract(e) => Some(e.player_id),
        ServerEvent::EntityDamage(e) => e.attacker_player_id,
        ServerEvent::EntityDeath(e) => e.killer_player_id,
        ServerEvent::ItemUse(e) => Some(e.player_id),
        ServerEvent::ScriptModalAction(e) => Some(e.player_id),
        ServerEvent::ServerTick(_) | ServerEvent::Custom(_) => None,
    };
    if let Some(pid) = attach_player_id {
        let ph = build_player_handle(vm, core, mts.player_mt, pid)?;
        if !matches!(ph, LuaValue::Nil) {
            vm.table_set_str(t, "player", ph)?;
        }
    }
    let attach_entity_id = match ev {
        ServerEvent::EntityInteract(e) => Some(e.entity_id),
        ServerEvent::EntityDamage(e) => Some(e.entity_id),
        ServerEvent::EntityDeath(e) => Some(e.entity_id),
        _ => None,
    };
    if let Some(eid) = attach_entity_id {
        let eh = build_entity_handle(vm, core, mts.entity_mt, eid)?;
        if !matches!(eh, LuaValue::Nil) {
            vm.table_set_str(t, "entity", eh)?;
        }
    }
    let attach_dim = match ev {
        ServerEvent::PlayerMoveBlock(e) => Some(e.dimension),
        ServerEvent::PlayerRegionEnter(e) | ServerEvent::PlayerRegionLeave(e) => Some(e.dimension),
        ServerEvent::PlayerRespawn(e) => Some(e.dimension),
        ServerEvent::BlockBreak(e) => Some(e.dimension),
        ServerEvent::BlockPlace(e) => Some(e.dimension),
        ServerEvent::BlockInteract(e) => Some(e.dimension),
        ServerEvent::EntitySpawn(e) => Some(e.dimension),
        ServerEvent::EntityInteract(e) => Some(e.dimension),
        ServerEvent::EntityDamage(e) => Some(e.dimension),
        ServerEvent::EntityDeath(e) => Some(e.dimension),
        ServerEvent::ItemUse(e) => Some(e.dimension),
        _ => None,
    };
    if let Some(dim) = attach_dim {
        let player_wid = attach_player_id
            .and_then(|pid| core.players.get(&pid))
            .map(|p| p.world_id);
        let wh = if let Some(wid) = player_wid {
            build_world_handle_by_id(vm, core, mts.world_mt, wid)?
        } else {
            build_world_handle(vm, mts.world_mt, dim)?
        };
        vm.table_set_str(t, "world", wh)?;
    }
    Ok(t)
}

/// Przepisuje modyfikacje dokonane przez listener Lua na tabeli `ev` z powrotem do `ServerEvent`.
pub fn apply_lua_event_mutations(vm: &LuaVm, table_id: TableId, ev: &mut ServerEvent) {
    let Some(tbl) = vm.get_table(table_id) else {
        return;
    };
    let cancelled = tbl.get_str("cancelled").is_truthy();
    ev.set_cancelled(cancelled);

    match ev {
        ServerEvent::PlayerJoin(e) => {
            if let LuaValue::Str(s) = tbl.get_str("join_message") {
                e.join_message = Some(s);
            }
        }
        ServerEvent::PlayerQuit(e) => {
            if let LuaValue::Str(s) = tbl.get_str("quit_message") {
                e.quit_message = Some(s);
            }
        }
        ServerEvent::PlayerChat(e) => {
            if let LuaValue::Str(s) = tbl.get_str("message") {
                e.message = s;
            }
        }
        ServerEvent::PlayerDamage(e) => {
            if let Some(d) = tbl.get_str("damage").as_f64() {
                e.damage = (d as f32).max(0.0);
            }
            if let Some(kx) = tbl.get_str("knockback_x").as_f64() {
                e.knockback_x = kx as f32;
            }
            if let Some(kz) = tbl.get_str("knockback_z").as_f64() {
                e.knockback_z = kz as f32;
            }
        }
        ServerEvent::PlayerDeath(e) => {
            if let LuaValue::Bool(b) = tbl.get_str("keep_inventory") {
                e.keep_inventory = b;
            }
            if let LuaValue::Str(s) = tbl.get_str("death_message") {
                e.death_message = Some(s);
            }
        }
        ServerEvent::PlayerRespawn(e) => {
            if let Some(dim) = tbl.get_str("dimension").as_i64() {
                e.dimension = DimensionId::from_u8(dim as u8);
            }
            if let Some(pos_tid) = tbl.get_str("pos").as_table() {
                if let Some(pt) = vm.get_table(pos_tid) {
                    let x = pt.get_str("x").as_f64().unwrap_or(e.pos.x as f64) as f32;
                    let y = pt.get_str("y").as_f64().unwrap_or(e.pos.y as f64) as f32;
                    let z = pt.get_str("z").as_f64().unwrap_or(e.pos.z as f64) as f32;
                    e.pos = Vec3::new(x, y, z);
                }
            }
        }
        ServerEvent::BlockBreak(e) => {
            if let LuaValue::Bool(b) = tbl.get_str("drop_items") {
                e.drop_items = b;
            }
        }
        ServerEvent::BlockInteract(e) => {
            if let LuaValue::Bool(b) = tbl.get_str("cancel_vanilla") {
                e.cancel_vanilla = b;
            }
        }
        ServerEvent::EntityDamage(e) => {
            if let Some(d) = tbl.get_str("damage").as_f64() {
                e.damage = (d as f32).max(0.0);
            }
        }
        _ => {}
    }
}

pub(super) fn handle_events_cmd_task(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    scheduler: &mut ScriptScheduler,
    store: &mut ScriptStore,
    owner: OwnerId,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    match func {
        HostFn::Require => {
            let mod_name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("require expects module name string".to_string()))?
                .to_string();
            if let Some(cached) = plugin.loaded_modules.get(&mod_name) {
                return Ok(HostAction::Return(vec![cached.clone()]));
            }
            if plugin.loading_modules.contains(&mod_name) {
                return Err(LuaError::Runtime(format!(
                    "circular require detected for '{}'",
                    mod_name
                )));
            }
            let (rel_path, source) = plugin
                .package
                .resolve_module(&mod_name)
                .map_err(LuaError::Runtime)?;
            let src_owned = source.to_string();
            let closure = plugin.vm.load_chunk(&rel_path, &src_owned)?;
            plugin.loading_modules.push(mod_name.clone());
            Ok(HostAction::RunModule {
                module_name: mod_name,
                closure,
            })
        }
        HostFn::ServerLog => {
            let msg = args
                .iter()
                .map(|v| v.to_lua_string())
                .collect::<Vec<_>>()
                .join(" ");
            core.emit(ServerOutgoing::ConsoleLog(format!(
                "[SCRIPT:{}] {}",
                plugin.manifest.id, msg
            )));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::ServerBroadcast => {
            let text = args.first().map(|v| v.to_lua_string()).unwrap_or_default();
            core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
                sender: "Server".to_string(),
                text,
                is_system: true,
            }));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::ServerExecute => {
            let line = args
                .first()
                .map(|v| v.to_lua_string())
                .ok_or_else(|| LuaError::InvalidApi("server.execute expects command string".to_string()))?;
            let cmd_name = line
                .trim()
                .trim_start_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            // DLACZEGO: Skrypty nie mogą eskalować uprawnień ani zatrzymywać/modyfikować serwera
            // przez konsolowe komendy administracyjne.
            if matches!(
                cmd_name.as_str(),
                "op" | "deop" | "ban" | "unban" | "pardon" | "stop" | "exit" | "quit" | "script"
                    | "save-all"
            ) {
                return Err(LuaError::InvalidApi(format!(
                    "server.execute is not allowed to run restricted command '/{cmd_name}'"
                )));
            }
            let sender_id = args.get(1).and_then(|v| v.as_i64()).map(|i| i as u32);
            Ok(HostAction::ReentrantExecuteCommand { sender_id, line })
        }
        HostFn::ServerTick => Ok(HostAction::Return(vec![LuaValue::Int(
            core.api.tick_counter as i64,
        )])),
        HostFn::ServerSimTime => Ok(HostAction::Return(vec![LuaValue::Float(core.sim_time)])),
        HostFn::ServerGetTime => Ok(HostAction::Return(vec![LuaValue::Float(core.time_of_day as f64)])),
        HostFn::ServerSetTime => {
            let t = args
                .first()
                .and_then(|v| v.as_f64())
                .ok_or_else(|| LuaError::InvalidApi("server.set_time expects number".to_string()))?;
            core.time_of_day = t as f32;
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::ServerGetWeather => {
            let label = match core.weather_type {
                1 => "rain",
                2 => "thunder",
                _ => "clear",
            };
            Ok(HostAction::Return(vec![LuaValue::Str(label.to_string())]))
        }
        HostFn::ServerSetWeather => {
            let w = args.first().map(|v| v.to_lua_string()).unwrap_or_default();
            core.weather_type = match w.to_ascii_lowercase().as_str() {
                "rain" | "1" => 1,
                "thunder" | "storm" | "2" => 2,
                _ => 0,
            };
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::ServerGetSpawn => {
            let t = plugin.vm.new_table()?;
            plugin.vm.table_set_str(t, "x", LuaValue::Float(core.config.spawn_pos.0 as f64))?;
            plugin.vm.table_set_str(t, "y", LuaValue::Float(core.config.spawn_pos.1 as f64))?;
            plugin.vm.table_set_str(t, "z", LuaValue::Float(core.config.spawn_pos.2 as f64))?;
            Ok(HostAction::Return(vec![LuaValue::Table(t)]))
        }
        HostFn::ServerSetSpawn => {
            let x = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(1).and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
            let z = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            core.config.spawn_pos = (x, y, z);
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::EventsOn | HostFn::EventsOnce => {
            let ev_name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("events.on expects event name".to_string()))?;
            let (kind, custom_filter) = if let Some(k) = event_name_to_kind(ev_name) {
                (k, None)
            } else {
                // Pozwala pisać `events.on("my_custom_event", fn)` bezpośrednio bez prefiksu
                (EventKind::Custom, Some(ev_name.to_string()))
            };
            let callback = args
                .get(1)
                .cloned()
                .ok_or_else(|| LuaError::InvalidApi("events.on expects callback function".to_string()))?;
            if !matches!(callback, LuaValue::Closure(_) | LuaValue::NativeFn(_)) {
                return Err(LuaError::InvalidApi("events.on #2 must be a function".to_string()));
            }
            let (priority, ignore_cancelled) = parse_listener_opts(&plugin.vm, args.get(2));
            let pin_id = plugin.vm.pin_value(callback);
            let is_once = matches!(func, HostFn::EventsOnce);
            let modal_action_filter = match ev_name.trim().to_ascii_lowercase().as_str() {
                "ui.modal_click" => Some(0u8),
                "ui.modal_close" => Some(1u8),
                _ => None,
            };
            let handle = if is_once {
                core.api_once(owner, kind, priority, ignore_cancelled, move |c, ev| {
                    if let Some(ref wanted) = custom_filter {
                        if let ServerEvent::Custom(ce) = ev {
                            if &ce.name != wanted {
                                return;
                            }
                        }
                    }
                    if let Some(wanted_ak) = modal_action_filter {
                        if let ServerEvent::ScriptModalAction(me) = ev {
                            if me.action_kind != wanted_ak {
                                return;
                            }
                        }
                    }
                    dispatch_lua_listener(c, owner, pin_id, ev);
                })
            } else {
                core.api_on(owner, kind, priority, ignore_cancelled, move |c, ev| {
                    if let Some(ref wanted) = custom_filter {
                        if let ServerEvent::Custom(ce) = ev {
                            if &ce.name != wanted {
                                return;
                            }
                        }
                    }
                    if let Some(wanted_ak) = modal_action_filter {
                        if let ServerEvent::ScriptModalAction(me) = ev {
                            if me.action_kind != wanted_ak {
                                return;
                            }
                        }
                    }
                    dispatch_lua_listener(c, owner, pin_id, ev);
                })
            };
            Ok(HostAction::Return(vec![LuaValue::Int(handle.0 as i64)]))
        }
        HostFn::EventsOff => {
            let raw = args
                .first()
                .and_then(|v| v.as_i64())
                .ok_or_else(|| LuaError::InvalidApi("events.off expects listener handle".to_string()))?;
            let removed = core.api_off(ListenerHandle(raw as u64));
            Ok(HostAction::Return(vec![LuaValue::Bool(removed)]))
        }
        HostFn::EventsEmit => {
            let name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("events.emit expects event name".to_string()))?
                .to_string();
            let payload = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            Ok(HostAction::ReentrantEmitCustom { name, payload })
        }
        HostFn::CommandsRegister => {
            let name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("commands.register expects name".to_string()))?
                .to_string();
            let spec_tbl = args
                .get(1)
                .and_then(|v| v.as_table())
                .ok_or_else(|| LuaError::InvalidApi("commands.register expects spec table".to_string()))?;
            let (aliases, perm, desc, usage, player_only, handler_val) = {
                let tbl = plugin
                    .vm
                    .get_table(spec_tbl)
                    .ok_or_else(|| LuaError::InvalidApi("invalid command spec table".to_string()))?;
                let desc = tbl.get_str("description").as_str().unwrap_or("").to_string();
                let usage = tbl.get_str("usage").as_str().unwrap_or("").to_string();
                let player_only = tbl.get_str("player_only").is_truthy();
                let perm = match tbl.get_str("permission") {
                    LuaValue::Str(s) => match s.trim().to_ascii_lowercase().as_str() {
                        "moderator" | "mod" | "1" => PermissionLevel::Moderator,
                        "gamemaster" | "gm" | "2" => PermissionLevel::GameMaster,
                        "admin" | "3" => PermissionLevel::Admin,
                        "owner" | "4" => PermissionLevel::Owner,
                        _ => PermissionLevel::Player,
                    },
                    LuaValue::Int(i) => PermissionLevel::from_u8(i as u8),
                    _ => PermissionLevel::Player,
                };
                let mut aliases = Vec::new();
                if let Some(at_id) = tbl.get_str("aliases").as_table() {
                    if let Some(at) = plugin.vm.get_table(at_id) {
                        for i in 1..=at.raw_len() {
                            if let LuaValue::Str(s) = at.get(&LuaValue::Int(i as i64)) {
                                aliases.push(s);
                            }
                        }
                    }
                }
                let handler = tbl.get_str("handler");
                (aliases, perm, desc, usage, player_only, handler)
            };
            if !matches!(handler_val, LuaValue::Closure(_) | LuaValue::NativeFn(_)) {
                return Err(LuaError::InvalidApi(
                    "commands.register spec.handler must be a function".to_string(),
                ));
            }
            let pin_id = plugin.vm.pin_value(handler_val);
            let def = ScriptCommandDef {
                owner,
                name,
                aliases,
                permission: perm,
                description: desc,
                usage,
                player_only,
                handler: Arc::new(move |c, ctx| {
                    dispatch_lua_command(c, owner, pin_id, ctx);
                }),
            };
            core.api_register_command(def)
                .map_err(|e| LuaError::InvalidApi(e.to_string()))?;
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::CommandsUnregister => {
            let name = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let removed = core.api.commands.unregister(name);
            Ok(HostAction::Return(vec![LuaValue::Bool(removed)]))
        }
        HostFn::TaskAfter | HostFn::TaskEvery | HostFn::TaskAfterTicks => {
            let delay = args
                .first()
                .and_then(|v| v.as_f64())
                .ok_or_else(|| LuaError::InvalidApi("task timer expects numeric delay".to_string()))?;
            let cb = args
                .get(1)
                .cloned()
                .ok_or_else(|| LuaError::InvalidApi("task timer expects callback".to_string()))?;
            if !matches!(cb, LuaValue::Closure(_) | LuaValue::NativeFn(_)) {
                return Err(LuaError::InvalidApi("task callback must be a function".to_string()));
            }
            let pin = plugin.vm.pin_value(cb);
            let handle = match func {
                HostFn::TaskAfter => scheduler.schedule_after(owner, core.sim_time, delay, pin),
                HostFn::TaskEvery => scheduler.schedule_every(owner, core.sim_time, delay, pin),
                HostFn::TaskAfterTicks => {
                    scheduler.schedule_after_ticks(owner, core.api.tick_counter, delay.max(1.0) as u64, pin)
                }
                _ => unreachable!(),
            };
            Ok(HostAction::Return(vec![LuaValue::Int(handle.0 as i64)]))
        }
        HostFn::TaskCancel => {
            let raw = args.first().and_then(|v| v.as_i64()).unwrap_or(0) as u64;
            if let Some(pin) = scheduler.cancel(owner, TaskHandle(raw)) {
                plugin.vm.unpin_value(pin);
                Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
            } else {
                Ok(HostAction::Return(vec![LuaValue::Bool(false)]))
            }
        }
        HostFn::TaskSpawn => {
            let Some(&LuaValue::Closure(cid)) = args.first() else {
                return Err(LuaError::InvalidApi("task.spawn expects Lua function".to_string()));
            };
            let child_args = args.into_iter().skip(1).collect();
            let child = plugin.vm.spawn_thread(cid, child_args)?;
            Ok(HostAction::SpawnThread {
                child,
                return_val: vec![LuaValue::Thread(child)],
            })
        }
        HostFn::TaskWait => {
            let secs = args.first().and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
            Ok(HostAction::ParkThread(WaitCondition::SimTime(
                core.sim_time + secs,
            )))
        }
        HostFn::TaskWaitTicks => {
            let ticks = args.first().and_then(|v| v.as_i64()).unwrap_or(1).max(1) as u64;
            Ok(HostAction::ParkThread(WaitCondition::Tick(
                core.api.tick_counter.saturating_add(ticks),
            )))
        }
        HostFn::TaskWaitEvent => {
            let name = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("task.wait_event expects event name".to_string()))?
                .to_string();
            let deadline = args
                .get(1)
                .and_then(|v| v.as_f64())
                .map(|s| core.sim_time + s.max(0.0));
            Ok(HostAction::ParkThread(WaitCondition::Event {
                event_name: name,
                deadline,
            }))
        }
        HostFn::StorePlayer => {
            let key = match args.first() {
                Some(LuaValue::Table(tid)) => plugin
                    .vm
                    .table_get_str(*tid, "name")
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase(),
                Some(LuaValue::Int(id)) => core
                    .players
                    .get(&(*id as u32))
                    .map(|p| p.nickname.to_ascii_lowercase())
                    .unwrap_or_else(|| id.to_string()),
                Some(v) => v.to_lua_string().to_ascii_lowercase(),
                None => return Err(LuaError::InvalidApi("store.player expects player or name".to_string())),
            };
            let bucket = make_store_bucket(&mut plugin.vm, plugin.metatables.store_mt, "player", &key)?;
            Ok(HostAction::Return(vec![LuaValue::Table(bucket)]))
        }
        HostFn::StoreWorld => {
            let dim = args.first().map(|v| v.to_lua_string()).unwrap_or_else(|| "overworld".to_string());
            let bucket = make_store_bucket(&mut plugin.vm, plugin.metatables.store_mt, "world", &dim)?;
            Ok(HostAction::Return(vec![LuaValue::Table(bucket)]))
        }
        HostFn::StoreGet | HostFn::StoreSet | HostFn::StoreDelete => {
            let tid = args
                .first()
                .and_then(|v| v.as_table())
                .ok_or_else(|| LuaError::InvalidApi("store method expects bucket self".to_string()))?;
            let scope = plugin.vm.table_get_str(tid, "__scope").to_lua_string();
            let target = plugin.vm.table_get_str(tid, "__target").to_lua_string();
            let key = args
                .get(1)
                .map(|v| v.to_lua_string())
                .ok_or_else(|| LuaError::InvalidApi("store method expects key".to_string()))?;
            let plugin_id = plugin.manifest.id.clone();

            match func {
                HostFn::StoreGet => {
                    let stored = store.plugin(&plugin_id).and_then(|ps| match scope.as_str() {
                        "player" => ps.get_player(&target, &key),
                        "world" => ps.get_world(&target, &key),
                        _ => ps.get_global(&key),
                    });
                    let out = match stored {
                        Some(sv) => store_to_lua(&mut plugin.vm, sv)?,
                        None => LuaValue::Nil,
                    };
                    Ok(HostAction::Return(vec![out]))
                }
                HostFn::StoreSet => {
                    let val = args.get(2).cloned().unwrap_or(LuaValue::Nil);
                    let sv = if matches!(val, LuaValue::Nil) {
                        None
                    } else {
                        Some(lua_to_store(&plugin.vm, &val)?)
                    };
                    let ps = store.plugin_mut(&plugin_id);
                    let res = match scope.as_str() {
                        "player" => ps.set_player(target, key, sv),
                        "world" => ps.set_world(target, key, sv),
                        _ => ps.set_global(key, sv),
                    };
                    res.map_err(LuaError::Runtime)?;
                    Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
                }
                HostFn::StoreDelete => {
                    let ps = store.plugin_mut(&plugin_id);
                    let _ = match scope.as_str() {
                        "player" => ps.set_player(target, key, None),
                        "world" => ps.set_world(target, key, None),
                        _ => ps.set_global(key, None),
                    };
                    Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
                }
                _ => unreachable!(),
            }
        }
        _ => unreachable!(),
    }
}

fn parse_listener_opts(vm: &LuaVm, opt: Option<&LuaValue>) -> (EventPriority, bool) {
    let Some(tid) = opt.and_then(|v| v.as_table()) else {
        return (EventPriority::Normal, false);
    };
    let Some(tbl) = vm.get_table(tid) else {
        return (EventPriority::Normal, false);
    };
    let prio = match tbl
        .get_str("priority")
        .as_str()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "lowest" => EventPriority::Lowest,
        "low" => EventPriority::Low,
        "high" => EventPriority::High,
        "highest" => EventPriority::Highest,
        "monitor" => EventPriority::Monitor,
        _ => EventPriority::Normal,
    };
    let ignore_cancelled = tbl.get_str("ignore_cancelled").is_truthy();
    (prio, ignore_cancelled)
}

fn set_ivec3(vm: &mut LuaVm, parent: TableId, field: &str, x: i32, y: i32, z: i32) -> Result<(), LuaError> {
    let t = vm.new_table()?;
    vm.table_set_str(t, "x", LuaValue::Int(x as i64))?;
    vm.table_set_str(t, "y", LuaValue::Int(y as i64))?;
    vm.table_set_str(t, "z", LuaValue::Int(z as i64))?;
    vm.table_set_str(parent, field, LuaValue::Table(t))
}

fn set_vec3(vm: &mut LuaVm, parent: TableId, field: &str, v: Vec3) -> Result<(), LuaError> {
    let t = vm.new_table()?;
    vm.table_set_str(t, "x", LuaValue::Float(v.x as f64))?;
    vm.table_set_str(t, "y", LuaValue::Float(v.y as f64))?;
    vm.table_set_str(t, "z", LuaValue::Float(v.z as f64))?;
    vm.table_set_str(parent, field, LuaValue::Table(t))
}
