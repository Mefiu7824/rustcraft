//! Autorytatywne wykonywanie komend JSON z `features::modding` po stronie `ServerCore`.
//! Obsługuje wszystkie warianty `ModAction` z weryfikacją uprawnień i pełną synchronizacją do klientów.

use crate::core::math::Vec3;
use crate::features::modding::{find_custom_block_by_name, ModAction, ModCommandDef};
use crate::features::net::protocol::ServerPacket;
use crate::features::ui::chat::parse_block_id;
use crate::features::world::{DimensionId, World};

use super::command_parse::parse_mob_kind;
use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::{add_server_item, emit_inventory_sync};
use super::permissions::PermissionLevel;

/// Wyznacza minimalny poziom uprawnień dla komendy zdefiniowanej w modzie JSON.
pub(super) fn required_level_for_mod_command(cmd_def: &ModCommandDef) -> PermissionLevel {
    let has_privileged_action = cmd_def
        .actions
        .iter()
        .any(|action| !matches!(action, ModAction::Message(_)));
    if has_privileged_action {
        PermissionLevel::GameMaster
    } else {
        PermissionLevel::Player
    }
}

/// Wykonuje komendę zdefiniowaną w JSON-ie moda autorytatywnie na `ServerCore`.
pub(super) fn execute_mod_command_server(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    caller_level: PermissionLevel,
    cmd_def: &ModCommandDef,
) {
    let required = required_level_for_mod_command(cmd_def);
    if caller_level < required {
        core.send_system(sender_id, "You do not have permission to use this command.");
        return;
    }

    for action in &cmd_def.actions {
        match action {
            ModAction::Message(msg) => {
                core.send_system(sender_id, msg.clone());
            }
            ModAction::Give { item, count } => {
                let Some(sid) = sender_id else {
                    core.send_system(None, "Mod 'give' action must be executed by a player.");
                    continue;
                };
                let resolved = parse_block_id(item).or_else(|| find_custom_block_by_name(item));
                let Some(block) = resolved else {
                    core.send_system(sender_id, format!("Unknown item in mod command: {item}"));
                    continue;
                };
                let qty = (*count).clamp(1, 64);
                let leftover = if let Some(p) = core.players.get_mut(&sid) {
                    add_server_item(&mut p.inventory, block, qty, block.max_durability())
                } else {
                    qty
                };
                emit_inventory_sync(core, sid);
                let given = qty.saturating_sub(leftover);
                if given > 0 {
                    core.send_system(
                        sender_id,
                        format!("Gave {given} [{}]", block.name()),
                    );
                } else {
                    core.send_system(sender_id, "Inventory is full.");
                }
            }
            ModAction::Heal => {
                let Some(sid) = sender_id else {
                    core.send_system(None, "Mod 'heal' action must be executed by a player.");
                    continue;
                };
                if let Some(p) = core.players.get_mut(&sid) {
                    p.health = p.max_health;
                    p.hunger = p.max_hunger;
                    p.saturation = 5.0f32.min(p.max_hunger);
                    p.exhaustion = 0.0;
                    p.air = p.max_air;
                    p.fire_timer = 0.0;
                }
                core.send_vitals(sid);
                core.send_system(sender_id, "Restored full health and hunger.");
            }
            ModAction::FlyToggle => {
                let Some(sid) = sender_id else {
                    core.send_system(None, "Mod 'fly_toggle' action must be executed by a player.");
                    continue;
                };
                let enabled = if let Some(p) = core.players.get_mut(&sid) {
                    p.allow_fly = !p.allow_fly;
                    p.allow_fly
                } else {
                    false
                };
                core.send_permissions(sid);
                core.send_system(
                    sender_id,
                    format!("Flight mode: {}", if enabled { "ENABLED" } else { "DISABLED" }),
                );
            }
            ModAction::Time(ticks) => {
                if !ticks.is_finite() {
                    continue;
                }
                let frac = ticks.rem_euclid(24_000.0) / 24_000.0;
                let value = World::DAY_DURATION * frac;
                core.time_of_day = value;
                core.emit(ServerOutgoing::Broadcast(ServerPacket::TimeSync {
                    time_of_day: value,
                }));
                core.send_system(sender_id, format!("Time set to {:.0} ticks", ticks));
            }
            ModAction::SpawnMob { mob, count } => {
                let Some(sid) = sender_id else {
                    core.send_system(None, "Mod 'spawn_mob' action must be executed by a player.");
                    continue;
                };
                let Some(kind) = parse_mob_kind(mob) else {
                    core.send_system(sender_id, format!("Unknown mob type in mod command: {mob}"));
                    continue;
                };
                let qty = (*count as usize).clamp(1, 20);
                let Some((px, py, pz, yaw, dim)) = core.players.get(&sid).map(|p| {
                    (
                        p.x,
                        p.y,
                        p.z,
                        p.yaw,
                        DimensionId::from_u8(p.dimension),
                    )
                }) else {
                    continue;
                };
                let (fx, fz) = (yaw.sin(), yaw.cos());
                for i in 0..qty {
                    let dist = 2.0 + i as f32 * 0.8;
                    core.entities
                        .spawn_mob(dim, kind, Vec3::new(px + fx * dist, py, pz + fz * dist));
                }
                core.send_system(sender_id, format!("Spawned {qty} {}(s)", kind.name()));
            }
            ModAction::ClearInventory => {
                let Some(sid) = sender_id else {
                    core.send_system(None, "Mod 'clear_inventory' action must be executed by a player.");
                    continue;
                };
                if let Some(p) = core.players.get_mut(&sid) {
                    p.inventory.hotbar = [None; 10];
                    p.inventory.main = [None; 27];
                    p.inventory.armor = [None; 4];
                    p.inventory.offhand = None;
                    p.cursor_item = None;
                }
                emit_inventory_sync(core, sid);
                core.send_system(sender_id, "Cleared player inventory.");
            }
        }
    }
}
