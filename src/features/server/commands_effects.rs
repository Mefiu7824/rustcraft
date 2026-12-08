//! Komendy teleportacji, efektów gracza oraz spawnowania mobów w `ServerCore`.

use crate::features::net::protocol::ServerPacket;

use super::command_parse::{parse_coord, parse_mob_kind};
use super::core::{ServerCore, ServerOutgoing};

pub(super) fn cmd_tp(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    match args {
        [target_name] => {
            let Some(sid) = sender_id else {
                core.send_system(sender_id, "Usage: tp <player1> <player2> OR tp <player> <x> <y> <z>");
                return;
            };
            let Some(tid) = core.find_player_id_by_name(target_name) else {
                core.send_system(sender_id, format!("Player '{}' not found", target_name));
                return;
            };
            let (x, y, z, dim, tnick) = {
                let t = &core.players[&tid];
                (t.x, t.y, t.z, t.dimension, t.nickname.clone())
            };
            teleport_player(core, sid, x, y, z, dim);
            core.send_system(Some(sid), format!("Teleported to {tnick}"));
        }
        [p1_name, p2_name] => {
            let Some(p1_id) = core.find_player_id_by_name(p1_name) else {
                core.send_system(sender_id, format!("Player '{}' not found", p1_name));
                return;
            };
            let Some(p2_id) = core.find_player_id_by_name(p2_name) else {
                core.send_system(sender_id, format!("Target player '{}' not found", p2_name));
                return;
            };
            let (x, y, z, dim, p2_nick) = {
                let p2 = &core.players[&p2_id];
                (p2.x, p2.y, p2.z, p2.dimension, p2.nickname.clone())
            };
            let p1_nick = core.players[&p1_id].nickname.clone();
            teleport_player(core, p1_id, x, y, z, dim);
            core.send_system(sender_id, format!("Teleported {p1_nick} to {p2_nick}"));
        }
        [xs, ys, zs] => {
            let Some(sid) = sender_id else {
                core.send_system(sender_id, "Usage: tp <player> <x> <y> <z>");
                return;
            };
            let (cx, cy, cz, dim) = {
                let p = &core.players[&sid];
                (p.x, p.y, p.z, p.dimension)
            };
            if let (Some(x), Some(y), Some(z)) =
                (parse_coord(xs, cx), parse_coord(ys, cy), parse_coord(zs, cz))
            {
                teleport_player(core, sid, x, y, z, dim);
                core.send_system(Some(sid), format!("Teleported to {x:.1}, {y:.1}, {z:.1}"));
            } else {
                core.send_system(sender_id, "Invalid coordinates.");
            }
        }
        [p_name, xs, ys, zs] => {
            let Some(pid) = core.find_player_id_by_name(p_name) else {
                core.send_system(sender_id, format!("Player '{}' not found", p_name));
                return;
            };
            let (cx, cy, cz, dim, pnick) = {
                let p = &core.players[&pid];
                (p.x, p.y, p.z, p.dimension, p.nickname.clone())
            };
            if let (Some(x), Some(y), Some(z)) =
                (parse_coord(xs, cx), parse_coord(ys, cy), parse_coord(zs, cz))
            {
                teleport_player(core, pid, x, y, z, dim);
                core.send_system(sender_id, format!("Teleported {pnick} to ({x:.1}, {y:.1}, {z:.1})"));
            } else {
                core.send_system(sender_id, "Coordinates must be numbers.");
            }
        }
        _ => core.send_system(sender_id, "Usage: /tp <player> | /tp <x> <y> <z> | /tp <p1> <p2>"),
    }
}

pub(super) fn cmd_back(core: &mut ServerCore, sender_id: Option<u32>) {
    let Some(sid) = sender_id else {
        core.send_system(None, "back must be run by a player.");
        return;
    };
    if !core.config.allow_back_command {
        core.send_system(Some(sid), "The /back command is disabled on this server.");
        return;
    }
    let Some((is_dead, prev)) = core
        .players
        .get(&sid)
        .map(|p| (p.is_dead, p.last_back_location))
    else {
        return;
    };
    if is_dead {
        core.send_system(Some(sid), "You must respawn before using /back.");
        return;
    }
    let Some((bx, by, bz, bdim)) = prev else {
        core.send_system(Some(sid), "No previous location to return to.");
        return;
    };
    teleport_player(core, sid, bx, by, bz, bdim);
    core.send_system(Some(sid), "Teleported to previous location.");
}

pub(super) fn teleport_player(
    core: &mut ServerCore,
    player_id: u32,
    x: f32,
    y: f32,
    z: f32,
    dimension: u8,
) {
    if let Some(p) = core.players.get_mut(&player_id) {
        p.last_back_location = Some((p.x, p.y, p.z, p.dimension));
        p.x = x;
        p.y = y;
        p.z = z;
        p.dimension = dimension;
        if p.world_id <= 1 {
            p.world_id = u16::from(dimension);
        }
    }
    core.reset_player_movement_state(player_id, (x, y, z));
    core.emit_teleport(player_id, x, y, z, dimension);
}

pub(super) fn cmd_player_effect(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    cmd: &str,
    args: &[&str],
) {
    let resolve_optional_target = |arg: Option<&&str>| -> Result<u32, &'static str> {
        if let Some(name) = arg {
            core.find_player_id_by_name(name).ok_or("Player not found")
        } else {
            sender_id.ok_or("Specify a target player from console")
        }
    };

    match cmd {
        "heal" | "kill" | "clear" => {
            let target_id = match resolve_optional_target(args.first()) {
                Ok(id) => id,
                Err(msg) => {
                    core.send_system(sender_id, msg);
                    return;
                }
            };
            let (effect, label) = match cmd {
                "heal" => (0u8, "Healed"),
                "kill" => (1u8, "Killed"),
                _ => (2u8, "Cleared inventory of"),
            };
            let tnick = core.players[&target_id].nickname.clone();
            match effect {
                0 => {
                    if let Some(tp) = core.players.get_mut(&target_id) {
                        tp.health = tp.max_health;
                        tp.hunger = tp.max_hunger;
                        tp.saturation = 5.0f32.min(tp.max_hunger);
                        tp.air = tp.max_air;
                        tp.fire_timer = 0.0;
                    }
                    core.send_vitals(target_id);
                }
                1 => {
                    core.handle_player_death(
                        target_id,
                        crate::features::player::DeathCause::Unknown,
                    );
                }
                _ => {
                    if let Some(tp) = core.players.get_mut(&target_id) {
                    tp.inventory.hotbar = [None; 10];
                    tp.inventory.main = [None; 27];
                    tp.inventory.armor = [None; 4];
                    tp.inventory.offhand = None;
                    tp.cursor_item = None;
                    }
                    super::inventory_auth::emit_inventory_sync(core, target_id);
                }
            }
            core.emit(ServerOutgoing::ToPlayer(
                target_id,
                ServerPacket::PlayerCommandEffect {
                    effect,
                    amplifier: 0,
                    duration: 0.0,
                },
            ));
            core.send_system(sender_id, format!("{label} {tnick}"));
        }
        "effect" => cmd_effect_sub(core, sender_id, args),
        _ => {}
    }
}

fn cmd_effect_sub(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(&sub) = args.first() else {
        core.send_system(
            sender_id,
            "Usage: /effect <give|clear> [@s|player] <jump_boost> [seconds|infinite] [amplifier]",
        );
        return;
    };
    if sub.eq_ignore_ascii_case("clear") {
        let (target_id, rest) = resolve_effect_target(core, sender_id, &args[1..]);
        let Some(target_id) = target_id else {
            core.send_system(sender_id, "Specify a player name from console.");
            return;
        };
        if !rest.is_empty() && !is_jump_boost(rest[0]) {
            core.send_system(
                sender_id,
                format!("Unknown effect '{}'. Available: jump_boost", rest[0]),
            );
            return;
        }
        core.set_player_jump_boost(target_id, None, 0.0);
        core.emit(ServerOutgoing::ToPlayer(
            target_id,
            ServerPacket::PlayerCommandEffect {
                effect: 4,
                amplifier: 0,
                duration: 0.0,
            },
        ));
        core.send_system(sender_id, "Cleared effects.");
        return;
    }

    let rem = if sub.eq_ignore_ascii_case("give") { &args[1..] } else { args };
    let (target_id, rest) = resolve_effect_target(core, sender_id, rem);
    let Some(target_id) = target_id else {
        core.send_system(sender_id, "Usage: /effect give [@s|player] jump_boost [seconds|infinite] [amplifier]");
        return;
    };
    let Some(&eff_name) = rest.first() else {
        core.send_system(sender_id, "Usage: /effect give [@s|player] jump_boost [seconds|infinite] [amplifier]");
        return;
    };
    if !is_jump_boost(eff_name) {
        core.send_system(sender_id, format!("Unknown effect '{eff_name}'. Available: jump_boost"));
        return;
    }
    let duration = match rest.get(1) {
        None => 30.0,
        Some(&t) if t.eq_ignore_ascii_case("infinite") || t.eq_ignore_ascii_case("inf") => -1.0,
        Some(&t) => match t.parse::<f32>() {
            Ok(v) if v.is_finite() && v >= 0.0 => v,
            _ => {
                core.send_system(sender_id, "Invalid duration.");
                return;
            }
        },
    };
    let amplifier = match rest.get(2) {
        None => 0u8,
        Some(&t) => match t.parse::<u8>() {
            Ok(v) => v,
            Err(_) => {
                core.send_system(sender_id, "Invalid amplifier (0..=255).");
                return;
            }
        },
    };
    core.set_player_jump_boost(target_id, Some(amplifier), duration);
    core.emit(ServerOutgoing::ToPlayer(
        target_id,
        ServerPacket::PlayerCommandEffect {
            effect: 3,
            amplifier,
            duration,
        },
    ));
    core.send_system(sender_id, format!("Applied Jump Boost (amplifier {amplifier})"));
}

fn resolve_effect_target<'a>(
    core: &ServerCore,
    sender_id: Option<u32>,
    rem: &'a [&'a str],
) -> (Option<u32>, &'a [&'a str]) {
    match rem.first() {
        Some(&tok) if tok.starts_with('@') => (sender_id, &rem[1..]),
        Some(&tok) => {
            if let Some(pid) = core.find_player_id_by_name(tok) {
                (Some(pid), &rem[1..])
            } else {
                (sender_id, rem)
            }
        }
        None => (sender_id, rem),
    }
}

fn is_jump_boost(tok: &str) -> bool {
    matches!(
        tok.trim().to_ascii_lowercase().as_str(),
        "jump_boost" | "minecraft:jump_boost" | "jump"
    )
}

pub(super) fn cmd_spawnmob(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(sid) = sender_id else {
        core.send_system(sender_id, "spawnmob must be run by a player.");
        return;
    };
    let Some(kind) = args.first().and_then(|s| parse_mob_kind(s)) else {
        core.send_system(sender_id, "Usage: /spawnmob <pig|cow|chicken|sheep|zombie|skeleton|reaper|spider|villager|iron_golem> [count]");
        return;
    };
    let count = args
        .get(1)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let (px, py, pz, yaw, dim) = {
        let p = &core.players[&sid];
        (p.x, p.y, p.z, p.yaw, crate::features::world::DimensionId::from_u8(p.dimension))
    };
    let (fx, fz) = (yaw.sin(), yaw.cos());
    for i in 0..count {
        let dist = 2.0 + i as f32 * 0.8;
        core.entities.spawn_mob(
            dim,
            kind,
            crate::core::math::Vec3::new(px + fx * dist, py, pz + fz * dist),
        );
    }
    core.send_system(sender_id, format!("Spawned {count} {:?}(s)", kind));
}
