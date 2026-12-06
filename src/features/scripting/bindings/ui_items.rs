//! Wiązania domenowe Lua dla Fazy F3: `ui.*`, `teams.*`, `items.*`, `task.wait_dialog`,
//! prędkości i dźwięków gracza (`p:set_velocity`, `p:set_team`, `p:send_title`, `p:send_actionbar`,
//! `p:play_sound`) oraz cząsteczek i dźwięków świata (`w:spawn_particles`, `w:play_sound`).

use std::collections::HashMap;

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    HudOverlayOp, ItemMetaEntry, PlayerItemStack, ScriptModalChoice, ScriptModalGridItem,
    ScriptModalKind, ServerPacket,
};
use crate::features::server::api::{ActivePlayerModal, OpenModalKind, OwnerId};
use crate::features::server::{ServerCore, ServerOutgoing};

use super::super::host::ScriptPlugin;
use super::super::lua::{LuaError, LuaValue, LuaVm};
use super::super::scheduler::WaitCondition;
use super::world_player::{
    build_player_handle, extract_item_spec, extract_player_id, parse_rgb_color,
};
use super::{HostAction, HostFn};

pub(super) fn handle_ui_teams_items(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    owner: OwnerId,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    match func {
        HostFn::UiSendTitle | HostFn::PlayerSendTitle => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let (title, subtitle, fade_in, stay, fade_out) =
                parse_title_args(&plugin.vm, &args[1..])?;
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::ShowTitle {
                        title,
                        subtitle,
                        fade_in,
                        stay,
                        fade_out,
                    },
                },
            ));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiSendActionBar | HostFn::PlayerSendActionbar => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let text = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let duration = args
                .get(2)
                .and_then(|v| v.as_f64())
                .map(|d| (d as f32).clamp(0.1, 30.0))
                .unwrap_or(2.0);
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::ActionBar { text, duration },
                },
            ));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiSidebarSet => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let title = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let lines = parse_sidebar_lines(&plugin.vm, args.get(2));
            core.api.ui.set_sidebar_owner(pid, owner);
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::SetSidebar { title, lines },
                },
            ));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiSidebarClear => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            core.api.ui.clear_sidebar(pid);
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::ClearSidebar,
                },
            ));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiBossbarShow => {
            let (targets, bar_id, title, progress, color) =
                parse_bossbar_show_args(&plugin.vm, core, &args)?;
            core.api
                .ui
                .upsert_bossbar(owner, bar_id.clone(), targets.iter().copied());
            for pid in targets {
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::HudOverlay {
                        op: HudOverlayOp::UpsertBossBar {
                            bar_id: bar_id.clone(),
                            title: title.clone(),
                            progress,
                            color,
                        },
                    },
                ));
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiBossbarUpdate => {
            let bar_id = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("ui.bossbar_update expects bar_id".to_string()))?
                .to_string();
            let progress = args
                .get(1)
                .and_then(|v| v.as_f64())
                .map(|p| (p as f32).clamp(0.0, 1.0))
                .unwrap_or(1.0);
            let title = args
                .get(2)
                .and_then(|v| (!matches!(v, LuaValue::Nil)).then(|| v.to_lua_string()))
                .unwrap_or_default();
            let color = args
                .get(3)
                .and_then(|v| parse_rgb_color(&plugin.vm, Some(v)))
                .unwrap_or([220, 60, 120]);
            let targets: Vec<u32> = core.players.keys().copied().collect();
            for pid in targets {
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::HudOverlay {
                        op: HudOverlayOp::UpsertBossBar {
                            bar_id: bar_id.clone(),
                            title: title.clone(),
                            progress,
                            color,
                        },
                    },
                ));
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiBossbarHide => {
            let (targets, bar_id) = parse_bossbar_hide_args(&plugin.vm, core, &args)?;
            for pid in targets {
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::HudOverlay {
                        op: HudOverlayOp::RemoveBossBar {
                            bar_id: bar_id.clone(),
                        },
                    },
                ));
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::UiOpenGrid => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let modal_id = args
                .get(1)
                .map(|v| v.to_lua_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| LuaError::InvalidApi("ui.open_grid expects modal_id".to_string()))?;
            let title = args.get(2).map(|v| v.to_lua_string()).unwrap_or_default();
            let rows = args.get(3).and_then(|v| v.as_i64()).unwrap_or(3).clamp(1, 6) as u8;
            let (items, slot_map) = parse_grid_items(&plugin.vm, core, owner, rows, args.get(4));
            let replaced = core.api.ui.set_modal(
                pid,
                ActivePlayerModal {
                    owner,
                    modal_id: modal_id.clone(),
                    kind: OpenModalKind::Grid {
                        rows,
                        slots: slot_map,
                    },
                },
            );
            core.flush_api_sync();
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::ScriptModalOpen {
                    modal_id,
                    title,
                    kind: ScriptModalKind::Grid { rows, items },
                },
            ));
            if let Some(prev) = replaced {
                return Ok(HostAction::WakeDialogWaiters {
                    player_id: pid,
                    modal_id: prev.modal_id,
                    choice_id: None,
                    return_val: vec![LuaValue::Bool(true)],
                });
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::UiOpenDialog => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let modal_id = args
                .get(1)
                .map(|v| v.to_lua_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| LuaError::InvalidApi("ui.open_dialog expects modal_id".to_string()))?;
            let speaker = args.get(2).map(|v| v.to_lua_string()).unwrap_or_default();
            let text = args.get(3).map(|v| v.to_lua_string()).unwrap_or_default();
            let (choices, choice_ids) = parse_dialog_choices(&plugin.vm, args.get(4));
            let portrait_skin = args
                .get(5)
                .and_then(|v| (!matches!(v, LuaValue::Nil)).then(|| v.to_lua_string()))
                .unwrap_or_default();
            let replaced = core.api.ui.set_modal(
                pid,
                ActivePlayerModal {
                    owner,
                    modal_id: modal_id.clone(),
                    kind: OpenModalKind::Dialog { choice_ids },
                },
            );
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::ScriptModalOpen {
                    modal_id,
                    title: speaker.clone(),
                    kind: ScriptModalKind::Dialog {
                        speaker,
                        portrait_skin,
                        text,
                        choices,
                    },
                },
            ));
            if let Some(prev) = replaced {
                return Ok(HostAction::WakeDialogWaiters {
                    player_id: pid,
                    modal_id: prev.modal_id,
                    choice_id: None,
                    return_val: vec![LuaValue::Bool(true)],
                });
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::UiCloseModal => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let filter_id = args.get(1).and_then(|v| v.as_str()).unwrap_or("");
            if let Some(closed) = core.api.ui.take_modal_matching(pid, filter_id) {
                core.emit(ServerOutgoing::ToPlayer(
                    pid,
                    ServerPacket::ScriptModalClose {
                        modal_id: closed.modal_id.clone(),
                    },
                ));
                return Ok(HostAction::WakeDialogWaiters {
                    player_id: pid,
                    modal_id: closed.modal_id,
                    choice_id: None,
                    return_val: vec![LuaValue::Bool(true)],
                });
            }
            Ok(HostAction::Return(vec![LuaValue::Bool(false)]))
        }
        HostFn::TaskWaitDialog => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let (modal_id, deadline) = match args.get(1) {
                Some(LuaValue::Int(secs)) => (
                    String::new(),
                    Some(core.sim_time + (*secs as f64).max(0.0)),
                ),
                Some(LuaValue::Float(secs)) => {
                    (String::new(), Some(core.sim_time + secs.max(0.0)))
                }
                _ => {
                    let mid = args
                        .get(1)
                        .and_then(|v| (!matches!(v, LuaValue::Nil)).then(|| v.to_lua_string()))
                        .unwrap_or_default();
                    let dl = args
                        .get(2)
                        .and_then(|v| v.as_f64())
                        .map(|s| core.sim_time + s.max(0.0));
                    (mid, dl)
                }
            };
            Ok(HostAction::ParkThread(WaitCondition::Dialog {
                player_id: pid,
                modal_id,
                deadline,
            }))
        }
        HostFn::TeamsCreate => {
            let id = args
                .first()
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| LuaError::InvalidApi("teams.create expects team id".to_string()))?
                .to_string();
            let (prefix, color, friendly_fire) = if let Some(tid) = args.get(1).and_then(|v| v.as_table()) {
                let Some(tbl) = plugin.vm.get_table(tid) else {
                    return Err(LuaError::InvalidApi("invalid team options table".to_string()));
                };
                let prefix = tbl.get_str("prefix").as_str().unwrap_or("").to_string();
                let color_val = tbl.get_str("color");
                let color = parse_rgb_color(&plugin.vm, Some(&color_val)).unwrap_or([255, 255, 255]);
                let ff = match tbl.get_str("friendly_fire") {
                    LuaValue::Bool(b) => b,
                    _ => false,
                };
                (prefix, color, ff)
            } else {
                let prefix = args
                    .get(1)
                    .and_then(|v| (!matches!(v, LuaValue::Nil)).then(|| v.to_lua_string()))
                    .unwrap_or_default();
                let color = parse_rgb_color(&plugin.vm, args.get(2)).unwrap_or([255, 255, 255]);
                let ff = args.get(3).map(|v| v.is_truthy()).unwrap_or(false);
                (prefix, color, ff)
            };
            core.api.teams.create(owner, id, prefix, color, friendly_fire);
            Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
        }
        HostFn::TeamsDelete => {
            let id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let removed = core.api.teams.delete(id);
            Ok(HostAction::Return(vec![LuaValue::Bool(removed)]))
        }
        HostFn::TeamsAdd => {
            let team_id = args
                .first()
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("teams.add expects team id".to_string()))?;
            let pid = extract_player_id(&plugin.vm, args.get(1))?;
            let ok = core.api.teams.assign_player(pid, Some(team_id));
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::TeamsRemove => {
            if args.len() >= 2 {
                let team_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
                let pid = extract_player_id(&plugin.vm, args.get(1))?;
                let matches = team_id.is_empty() || core.api.teams.player_team(pid) == Some(team_id);
                if matches {
                    core.api.teams.clear_player(pid);
                }
                Ok(HostAction::Return(vec![LuaValue::Bool(matches)]))
            } else {
                let pid = extract_player_id(&plugin.vm, args.first())?;
                core.api.teams.clear_player(pid);
                Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
            }
        }
        HostFn::TeamsMembers => {
            let team_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let pids = core.api.teams.members(team_id);
            let tbl = plugin.vm.new_table()?;
            let mt = plugin.metatables.player_mt;
            let mut idx = 1i64;
            for pid in pids {
                if core.players.contains_key(&pid) {
                    let h = build_player_handle(&mut plugin.vm, core, mt, pid)?;
                    plugin.vm.table_set(tbl, LuaValue::Int(idx), h)?;
                    idx += 1;
                }
            }
            Ok(HostAction::Return(vec![LuaValue::Table(tbl)]))
        }
        HostFn::TeamsGet => {
            let team_id = args.first().and_then(|v| v.as_str()).unwrap_or("");
            let Some(def) = core.api.teams.get(team_id).cloned() else {
                return Ok(HostAction::Return(vec![LuaValue::Nil]));
            };
            let tbl = plugin.vm.new_table()?;
            plugin.vm.table_set_str(tbl, "id", LuaValue::Str(def.id))?;
            plugin.vm.table_set_str(tbl, "prefix", LuaValue::Str(def.prefix))?;
            plugin
                .vm
                .table_set_str(tbl, "friendly_fire", LuaValue::Bool(def.friendly_fire))?;
            let col = plugin.vm.new_table()?;
            plugin.vm.table_set(col, LuaValue::Int(1), LuaValue::Int(def.color[0] as i64))?;
            plugin.vm.table_set(col, LuaValue::Int(2), LuaValue::Int(def.color[1] as i64))?;
            plugin.vm.table_set(col, LuaValue::Int(3), LuaValue::Int(def.color[2] as i64))?;
            plugin.vm.table_set_str(tbl, "color", LuaValue::Table(col))?;
            Ok(HostAction::Return(vec![LuaValue::Table(tbl)]))
        }
        HostFn::PlayerSetTeam => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let team_opt = args
                .get(1)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let ok = core.api.teams.assign_player(pid, team_opt);
            Ok(HostAction::Return(vec![LuaValue::Bool(ok)]))
        }
        HostFn::PlayerSetVelocity => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let vx = args.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let vy = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let vz = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            core.set_player_velocity(pid, vx, vy, vz);
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::PlayerPlaySound => {
            let pid = extract_player_id(&plugin.vm, args.first())?;
            let sound = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let volume = args.get(2).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let pitch = args.get(3).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            core.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::CustomSound {
                    sound_name: sound,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    is_3d: false,
                    volume: volume.clamp(0.0, 2.0),
                    pitch: pitch.clamp(0.25, 4.0),
                },
            ));
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::WorldsSpawnParticles => {
            let wid = super::world_f4::parse_world_id(&plugin.vm, core, args.first());
            let dim_u8 = core
                .worlds
                .world_env(wid)
                .map(|d| d.to_u8())
                .unwrap_or(0);
            let kind = args
                .get(1)
                .map(|v| v.to_lua_string())
                .unwrap_or_else(|| "flame".to_string());
            let x = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = args.get(4).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let count = args.get(5).and_then(|v| v.as_i64()).unwrap_or(16).clamp(1, 512) as u16;
            let spread = args.get(6).and_then(|v| v.as_f64()).unwrap_or(0.4) as f32;
            let color = parse_rgb_color(&plugin.vm, args.get(7)).unwrap_or([255, 255, 255]);
            let pkt = ServerPacket::ParticleBurst {
                kind,
                dimension: dim_u8,
                x,
                y,
                z,
                count,
                spread: spread.clamp(0.0, 16.0),
                r: color[0],
                g: color[1],
                b: color[2],
            };
            let targets: Vec<u32> = core
                .players
                .iter()
                .filter(|(_, p)| p.world_id == wid)
                .map(|(&pid, _)| pid)
                .collect();
            for pid in targets {
                core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::WorldsPlaySound => {
            let wid = super::world_f4::parse_world_id(&plugin.vm, core, args.first());
            let sound = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
            let x = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = args.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = args.get(4).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let volume = args.get(5).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let pitch = args.get(6).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let origin = Vec3::new(x, y, z);
            let pkt = ServerPacket::CustomSound {
                sound_name: sound,
                x,
                y,
                z,
                is_3d: true,
                volume: volume.clamp(0.0, 2.0),
                pitch: pitch.clamp(0.25, 4.0),
            };
            let targets: Vec<u32> = core
                .players
                .iter()
                .filter(|(_, p)| {
                    p.world_id == wid
                        && (Vec3::new(p.x, p.y, p.z) - origin).length_sq() <= 64.0 * 64.0
                })
                .map(|(&pid, _)| pid)
                .collect();
            for pid in targets {
                core.emit(ServerOutgoing::ToPlayer(pid, pkt.clone()));
            }
            Ok(HostAction::Return(Vec::new()))
        }
        HostFn::ItemsCreate => {
            let Some(tid) = args.first().and_then(|v| v.as_table()) else {
                return Err(LuaError::InvalidApi(
                    "items.create expects specification table".to_string(),
                ));
            };
            let (block, count, dur_opt, name, lore, tag, glint, unbreakable, color) = {
                let tbl = plugin
                    .vm
                    .get_table(tid)
                    .ok_or_else(|| LuaError::InvalidApi("invalid item spec table".to_string()))?;
                let block_val = tbl.get_str("block");
                let id_val = tbl.get_str("block_id");
                let (block, _, _) = extract_item_spec(
                    &plugin.vm,
                    if matches!(block_val, LuaValue::Nil) {
                        Some(&id_val)
                    } else {
                        Some(&block_val)
                    },
                )
                .ok_or_else(|| LuaError::InvalidApi("items.create unknown block".to_string()))?;
                let count = tbl.get_str("count").as_i64().unwrap_or(1).clamp(1, 64) as u8;
                let dur_opt = tbl
                    .get_str("durability")
                    .as_i64()
                    .map(|d| d.max(0) as u16);
                let name = tbl.get_str("name").as_str().unwrap_or("").to_string();
                let mut lore = Vec::new();
                if let Some(lid) = tbl.get_str("lore").as_table() {
                    if let Some(lt) = plugin.vm.get_table(lid) {
                        for i in 1..=lt.raw_len().min(16) {
                            let v = lt.get(&LuaValue::Int(i as i64));
                            if !matches!(v, LuaValue::Nil) {
                                lore.push(v.to_lua_string());
                            }
                        }
                    }
                }
                let tag = tbl.get_str("tag").as_str().unwrap_or("").to_string();
                let glint = tbl.get_str("glint").is_truthy();
                let unbreakable = tbl.get_str("unbreakable").is_truthy();
                let color_val = tbl.get_str("color");
                let color = parse_rgb_color(&plugin.vm, Some(&color_val));
                (block, count, dur_opt, name, lore, tag, glint, unbreakable, color)
            };
            let has_meta = !name.is_empty()
                || !lore.is_empty()
                || !tag.is_empty()
                || glint
                || unbreakable
                || color.is_some();
            let meta_id = if has_meta {
                let id = core.api.item_meta.register(
                    owner,
                    ItemMetaEntry {
                        meta_id: 0,
                        name,
                        lore,
                        tag,
                        glint,
                        unbreakable,
                        color,
                    },
                );
                core.flush_api_sync();
                id
            } else {
                0
            };
            let max_dur = block.max_durability();
            let durability = if max_dur > 0 {
                dur_opt.unwrap_or(max_dur).clamp(1, max_dur)
            } else {
                0
            };
            let out = plugin.vm.new_table()?;
            plugin.vm.table_set_str(
                out,
                "block",
                LuaValue::Str(block.variant_name().to_ascii_lowercase()),
            )?;
            plugin
                .vm
                .table_set_str(out, "block_id", LuaValue::Int(block.to_u8() as i64))?;
            plugin
                .vm
                .table_set_str(out, "count", LuaValue::Int(count as i64))?;
            plugin
                .vm
                .table_set_str(out, "durability", LuaValue::Int(durability as i64))?;
            plugin
                .vm
                .table_set_str(out, "meta_id", LuaValue::Int(meta_id as i64))?;
            Ok(HostAction::Return(vec![LuaValue::Table(out)]))
        }
        _ => unreachable!(),
    }
}

fn parse_title_args(
    vm: &LuaVm,
    args: &[LuaValue],
) -> Result<(String, String, f32, f32, f32), LuaError> {
    if let Some(tid) = args.first().and_then(|v| v.as_table()) {
        if let Some(tbl) = vm.get_table(tid) {
            let title = tbl.get_str("title").as_str().unwrap_or("").to_string();
            let sub = tbl.get_str("subtitle").as_str().unwrap_or("").to_string();
            let fade_in = tbl.get_str("fade_in").as_f64().unwrap_or(0.25) as f32;
            let stay = tbl.get_str("stay").as_f64().unwrap_or(2.5) as f32;
            let fade_out = tbl.get_str("fade_out").as_f64().unwrap_or(0.5) as f32;
            return Ok((
                title,
                sub,
                fade_in.clamp(0.0, 10.0),
                stay.clamp(0.1, 30.0),
                fade_out.clamp(0.0, 10.0),
            ));
        }
    }
    let title = args.first().map(|v| v.to_lua_string()).unwrap_or_default();
    let subtitle = args
        .get(1)
        .and_then(|v| (!matches!(v, LuaValue::Nil)).then(|| v.to_lua_string()))
        .unwrap_or_default();
    let fade_in = args.get(2).and_then(|v| v.as_f64()).unwrap_or(0.25) as f32;
    let stay = args.get(3).and_then(|v| v.as_f64()).unwrap_or(2.5) as f32;
    let fade_out = args.get(4).and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
    Ok((
        title,
        subtitle,
        fade_in.clamp(0.0, 10.0),
        stay.clamp(0.1, 30.0),
        fade_out.clamp(0.0, 10.0),
    ))
}

fn parse_sidebar_lines(vm: &LuaVm, val: Option<&LuaValue>) -> Vec<String> {
    let mut lines = Vec::new();
    let Some(tid) = val.and_then(|v| v.as_table()) else {
        return lines;
    };
    let Some(tbl) = vm.get_table(tid) else {
        return lines;
    };
    for i in 1..=tbl.raw_len().min(16) {
        let entry = tbl.get(&LuaValue::Int(i as i64));
        match entry {
            LuaValue::Table(etid) => {
                if let Some(et) = vm.get_table(etid) {
                    let text = et.get_str("text").to_lua_string();
                    lines.push(text);
                }
            }
            LuaValue::Nil => {}
            other => lines.push(other.to_lua_string()),
        }
    }
    lines
}

fn resolve_target_players(vm: &LuaVm, core: &ServerCore, val: &LuaValue) -> Option<Vec<u32>> {
    match val {
        LuaValue::Int(id) => Some(vec![*id as u32]),
        LuaValue::Table(tid) => {
            if let Some(id) = vm.table_get_str(*tid, "id").as_i64() {
                return Some(vec![id as u32]);
            }
            let tbl = vm.get_table(*tid)?;
            let mut list = Vec::new();
            for i in 1..=tbl.raw_len() {
                if let Ok(pid) = extract_player_id(vm, Some(&tbl.get(&LuaValue::Int(i as i64)))) {
                    list.push(pid);
                }
            }
            Some(list)
        }
        LuaValue::Str(s) if s.eq_ignore_ascii_case("all") => {
            Some(core.players.keys().copied().collect())
        }
        _ => None,
    }
}

fn parse_bossbar_show_args(
    vm: &LuaVm,
    core: &ServerCore,
    args: &[LuaValue],
) -> Result<(Vec<u32>, String, String, f32, [u8; 3]), LuaError> {
    if let Some(first) = args.first() {
        if let Some(targets) = resolve_target_players(vm, core, first) {
            let bar_id = args
                .get(1)
                .map(|v| v.to_lua_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| LuaError::InvalidApi("ui.bossbar_show expects bar_id".to_string()))?;
            let title = args.get(2).map(|v| v.to_lua_string()).unwrap_or_default();
            let progress = args.get(3).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let color = parse_rgb_color(vm, args.get(4)).unwrap_or([220, 60, 120]);
            return Ok((targets, bar_id, title, progress.clamp(0.0, 1.0), color));
        }
    }
    let bar_id = args
        .first()
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| LuaError::InvalidApi("ui.bossbar_show expects bar_id".to_string()))?
        .to_string();
    let title = args.get(1).map(|v| v.to_lua_string()).unwrap_or_default();
    let progress = args.get(2).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    let color = parse_rgb_color(vm, args.get(3)).unwrap_or([220, 60, 120]);
    let targets = args
        .get(4)
        .and_then(|v| resolve_target_players(vm, core, v))
        .unwrap_or_else(|| core.players.keys().copied().collect());
    Ok((targets, bar_id, title, progress.clamp(0.0, 1.0), color))
}

fn parse_bossbar_hide_args(
    vm: &LuaVm,
    core: &ServerCore,
    args: &[LuaValue],
) -> Result<(Vec<u32>, String), LuaError> {
    if let Some(first) = args.first() {
        if let Some(targets) = resolve_target_players(vm, core, first) {
            let bar_id = args
                .get(1)
                .map(|v| v.to_lua_string())
                .ok_or_else(|| LuaError::InvalidApi("ui.bossbar_hide expects bar_id".to_string()))?;
            return Ok((targets, bar_id));
        }
    }
    let bar_id = args
        .first()
        .and_then(|v| v.as_str())
        .ok_or_else(|| LuaError::InvalidApi("ui.bossbar_hide expects bar_id".to_string()))?
        .to_string();
    let targets = args
        .get(1)
        .and_then(|v| resolve_target_players(vm, core, v))
        .unwrap_or_else(|| core.players.keys().copied().collect());
    Ok((targets, bar_id))
}

fn parse_grid_items(
    vm: &LuaVm,
    core: &mut ServerCore,
    owner: OwnerId,
    rows: u8,
    val: Option<&LuaValue>,
) -> (Vec<ScriptModalGridItem>, HashMap<u16, PlayerItemStack>) {
    let mut items = Vec::new();
    let mut slots = HashMap::new();
    let max_slots = (rows as u16).saturating_mul(9);
    let Some(tid) = val.and_then(|v| v.as_table()) else {
        return (items, slots);
    };
    let Some(tbl) = vm.get_table(tid) else {
        return (items, slots);
    };
    for i in 1..=tbl.raw_len() {
        let Some(etid) = tbl.get(&LuaValue::Int(i as i64)).as_table() else {
            continue;
        };
        let Some(entry) = vm.get_table(etid) else {
            continue;
        };
        let slot = entry.get_str("slot").as_i64().unwrap_or((i - 1) as i64) as u16;
        if slot >= max_slots {
            continue;
        }
        let item_field = entry.get_str("item");
        let spec_val = if !matches!(item_field, LuaValue::Nil) {
            Some(item_field)
        } else {
            let blk = entry.get_str("block");
            if !matches!(blk, LuaValue::Nil) {
                Some(blk)
            } else {
                let bid = entry.get_str("block_id");
                (!matches!(bid, LuaValue::Nil)).then_some(bid)
            }
        };
        let (block, base_count, base_meta) = spec_val
            .as_ref()
            .and_then(|v| extract_item_spec(vm, Some(v)))
            .unwrap_or((BlockId::Stone, 1, 0));
        let count = entry
            .get_str("count")
            .as_i64()
            .map(|c| c.clamp(1, 64) as u8)
            .unwrap_or(base_count);
        let inline_name = entry.get_str("name").as_str().map(str::to_string);
        let mut inline_lore = Vec::new();
        if let Some(ltid) = entry.get_str("lore").as_table() {
            if let Some(lt) = vm.get_table(ltid) {
                for li in 1..=lt.raw_len().min(16) {
                    let lv = lt.get(&LuaValue::Int(li as i64));
                    if !matches!(lv, LuaValue::Nil) {
                        inline_lore.push(lv.to_lua_string());
                    }
                }
            }
        }
        let meta_override = entry.get_str("meta_id").as_i64().map(|m| m.max(0) as u32);
        let mut meta_id = meta_override.unwrap_or(base_meta);
        if meta_id == 0 && (inline_name.is_some() || !inline_lore.is_empty()) {
            meta_id = core.api.item_meta.register(
                owner,
                ItemMetaEntry {
                    meta_id: 0,
                    name: inline_name.unwrap_or_default(),
                    lore: inline_lore,
                    tag: String::new(),
                    glint: entry.get_str("glint").is_truthy(),
                    unbreakable: false,
                    color: None,
                },
            );
        }
        let stack = PlayerItemStack {
            block: block.to_u8(),
            count,
            durability: block.max_durability(),
            meta_id,
        };
        slots.insert(slot, stack);
        items.push(ScriptModalGridItem { slot, item: stack });
    }
    (items, slots)
}

fn parse_dialog_choices(
    vm: &LuaVm,
    val: Option<&LuaValue>,
) -> (Vec<ScriptModalChoice>, Vec<String>) {
    let mut choices = Vec::new();
    let mut ids = Vec::new();
    let Some(tid) = val.and_then(|v| v.as_table()) else {
        return (choices, ids);
    };
    let Some(tbl) = vm.get_table(tid) else {
        return (choices, ids);
    };
    for i in 1..=tbl.raw_len().min(8) {
        let item = tbl.get(&LuaValue::Int(i as i64));
        match item {
            LuaValue::Table(ctid) => {
                if let Some(ct) = vm.get_table(ctid) {
                    let id = ct
                        .get_str("id")
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| i.to_string());
                    let label = ct
                        .get_str("label")
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| ct.get_str("text").to_lua_string());
                    ids.push(id.clone());
                    choices.push(ScriptModalChoice {
                        choice_id: id,
                        label,
                    });
                }
            }
            LuaValue::Nil => {}
            other => {
                let id = i.to_string();
                ids.push(id.clone());
                choices.push(ScriptModalChoice {
                    choice_id: id,
                    label: other.to_lua_string(),
                });
            }
        }
    }
    (choices, ids)
}
