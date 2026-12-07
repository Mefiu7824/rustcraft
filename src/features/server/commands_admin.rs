//! Komendy administracyjne i rozgrywki `ServerCore` (`gamemode`, `fly`, `give`, `op`, `deop`, `kick`, `perms`).

use crate::features::ui::chat::parse_block_id;

use super::core::{ServerCore, ServerOutgoing};
use super::permissions::{gamemode_name, parse_gamemode, PermissionLevel};

pub(super) fn cmd_perms(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let info = if let Some(name) = args.first().copied() {
        if let Some(pid) = core.find_player_id_by_name(name) {
            let p = &core.players[&pid];
            format!(
                "{}: level={} ({}), gamemode={}, allow_fly={}",
                p.nickname,
                p.permission_level.to_u8(),
                p.permission_level.name(),
                gamemode_name(p.gamemode),
                p.allow_fly
            )
        } else {
            let lvl = core.ops.level_for(name);
            format!("{name} (offline): level={} ({})", lvl.to_u8(), lvl.name())
        }
    } else if let Some(sid) = sender_id {
        let Some(p) = core.players.get(&sid) else {
            return;
        };
        format!(
            "{}: level={} ({}), gamemode={}, allow_fly={}",
            p.nickname,
            p.permission_level.to_u8(),
            p.permission_level.name(),
            gamemode_name(p.gamemode),
            p.allow_fly
        )
    } else {
        "Console: level=4 (Owner)".to_string()
    };
    core.send_system(sender_id, info);
}

pub(super) fn cmd_gamemode(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(gm) = args.first().and_then(|s| parse_gamemode(s)) else {
        core.send_system(
            sender_id,
            "Usage: /gamemode <survival|creative|adventure|spectator> [player]",
        );
        return;
    };
    let target_id = match args.get(1) {
        Some(name) => match core.find_player_id_by_name(name) {
            Some(id) => id,
            None => {
                core.send_system(sender_id, format!("Player '{name}' not found"));
                return;
            }
        },
        None => match sender_id {
            Some(id) => id,
            None => {
                core.send_system(
                    sender_id,
                    "Usage: gamemode <survival|creative|adventure|spectator> <player>",
                );
                return;
            }
        },
    };
    let target_nick = {
        let Some(p) = core.players.get_mut(&target_id) else {
            return;
        };
        p.gamemode = gm;
        p.allow_fly = matches!(gm, 1 | 3);
        p.nickname.clone()
    };
    core.send_permissions(target_id);
    let label = gamemode_name(gm);
    core.send_system(Some(target_id), format!("Your game mode has been set to {label} Mode"));
    if sender_id != Some(target_id) {
        core.send_system(sender_id, format!("Set {target_nick}'s game mode to {label} Mode"));
    }
}

pub(super) fn cmd_fly(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let (target_id, explicit_state) = match args {
        [] => match sender_id {
            Some(id) => (id, None),
            None => {
                core.send_system(sender_id, "Usage: fly <player> [on|off]");
                return;
            }
        },
        [first] => {
            if let Some(b) = parse_bool_toggle(first) {
                match sender_id {
                    Some(id) => (id, Some(b)),
                    None => {
                        core.send_system(sender_id, "Usage: fly <player> [on|off]");
                        return;
                    }
                }
            } else if let Some(id) = core.find_player_id_by_name(first) {
                (id, None)
            } else {
                core.send_system(sender_id, format!("Player '{first}' not found"));
                return;
            }
        }
        [name, state, ..] => {
            let Some(id) = core.find_player_id_by_name(name) else {
                core.send_system(sender_id, format!("Player '{name}' not found"));
                return;
            };
            let Some(b) = parse_bool_toggle(state) else {
                core.send_system(sender_id, "Usage: /fly [player] [on|off]");
                return;
            };
            (id, Some(b))
        }
    };

    let (enabled, target_nick) = {
        let Some(p) = core.players.get_mut(&target_id) else {
            return;
        };
        p.allow_fly = explicit_state.unwrap_or(!p.allow_fly);
        (p.allow_fly, p.nickname.clone())
    };
    core.send_permissions(target_id);
    let status = if enabled { "ENABLED" } else { "DISABLED" };
    core.send_system(Some(target_id), format!("Flight mode: {status}"));
    if sender_id != Some(target_id) {
        core.send_system(sender_id, format!("Flight mode for {target_nick}: {status}"));
    }
}

fn parse_bool_toggle(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "enable" | "1" => Some(true),
        "off" | "false" | "disable" | "0" => Some(false),
        _ => None,
    }
}

pub(super) fn cmd_god(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let resolve_target = |tok: &str| -> Option<u32> {
        if tok.eq_ignore_ascii_case("@s") {
            sender_id
        } else {
            core.find_player_id_by_name(tok)
        }
    };
    let (target_id, explicit_state) = match args {
        [] => match sender_id {
            Some(id) => (id, None),
            None => {
                core.send_system(sender_id, crate::core::i18n::t("cmd.god.usage"));
                return;
            }
        },
        [first] => {
            if let Some(b) = parse_bool_toggle(first) {
                match sender_id {
                    Some(id) => (id, Some(b)),
                    None => {
                        core.send_system(sender_id, crate::core::i18n::t("cmd.god.usage"));
                        return;
                    }
                }
            } else if let Some(id) = resolve_target(first) {
                (id, None)
            } else {
                core.send_system(
                    sender_id,
                    crate::core::i18n::t_fmt("cmd.god.not_found", &[first]),
                );
                return;
            }
        }
        [target, state, ..] => {
            let Some(id) = resolve_target(target) else {
                core.send_system(
                    sender_id,
                    crate::core::i18n::t_fmt("cmd.god.not_found", &[target]),
                );
                return;
            };
            let Some(b) = parse_bool_toggle(state) else {
                core.send_system(sender_id, crate::core::i18n::t("cmd.god.usage"));
                return;
            };
            (id, Some(b))
        }
    };

    let (enabled, target_nick) = {
        let Some(p) = core.players.get_mut(&target_id) else {
            return;
        };
        p.god_mode = explicit_state.unwrap_or(!p.god_mode);
        if p.god_mode {
            p.fire_timer = 0.0;
            p.fire_damage_timer = 0.0;
            p.air = p.max_air;
            p.drowning_timer = 0.0;
            p.lava_timer = 0.0;
            p.cactus_timer = 0.0;
        }
        (p.god_mode, p.nickname.clone())
    };
    core.send_vitals(target_id);
    let self_key = if enabled {
        "cmd.god.enabled_self"
    } else {
        "cmd.god.disabled_self"
    };
    core.send_system(Some(target_id), crate::core::i18n::t(self_key));
    if sender_id != Some(target_id) {
        let other_key = if enabled {
            "cmd.god.enabled_other"
        } else {
            "cmd.god.disabled_other"
        };
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt(other_key, &[&target_nick]),
        );
    }
}

pub(super) fn cmd_setspawn(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    if let Some(sid) = sender_id {
        if core.players.get(&sid).is_some_and(|p| p.dimension != 0) {
            core.send_system(sender_id, crate::core::i18n::t("cmd.setspawn.rether_error"));
            return;
        }
    }

    let (bx, by, bz) = match args {
        [] => {
            let Some(sid) = sender_id else {
                core.send_system(sender_id, crate::core::i18n::t("cmd.setspawn.usage"));
                return;
            };
            let Some(p) = core.players.get(&sid) else {
                return;
            };
            let eye = if p.is_sneaking {
                crate::features::physics::CROUCH_EYE_OFFSET
            } else {
                crate::features::physics::STANDING_EYE_OFFSET
            };
            (
                p.x.floor() as i32,
                (p.y - eye).floor() as i32,
                p.z.floor() as i32,
            )
        }
        [xs, ys, zs] => {
            let (base_x, base_y, base_z) = sender_id
                .and_then(|sid| core.players.get(&sid))
                .map(|p| {
                    let eye = if p.is_sneaking {
                        crate::features::physics::CROUCH_EYE_OFFSET
                    } else {
                        crate::features::physics::STANDING_EYE_OFFSET
                    };
                    (p.x, p.y - eye, p.z)
                })
                .unwrap_or((0.0, 0.0, 0.0));
            let (Some(x), Some(y), Some(z)) = (
                super::command_parse::parse_coord(xs, base_x),
                super::command_parse::parse_coord(ys, base_y),
                super::command_parse::parse_coord(zs, base_z),
            ) else {
                core.send_system(sender_id, crate::core::i18n::t("cmd.setspawn.invalid_coords"));
                return;
            };
            if !x.is_finite()
                || !y.is_finite()
                || !z.is_finite()
                || y < 0.0
                || y > (crate::features::world::CHUNK_SIZE_Y as f32 + 16.0)
            {
                core.send_system(sender_id, crate::core::i18n::t("cmd.setspawn.invalid_coords"));
                return;
            }
            (x.floor() as i32, y.floor() as i32, z.floor() as i32)
        }
        _ => {
            core.send_system(sender_id, crate::core::i18n::t("cmd.setspawn.usage"));
            return;
        }
    };

    let spawn_y = by.clamp(0, crate::features::world::CHUNK_SIZE_Y + 16) as f32
        + crate::features::physics::STANDING_EYE_OFFSET;
    core.config.spawn_pos = (bx as f32 + 0.5, spawn_y, bz as f32 + 0.5);
    let _ = core.world.persistence.save_level_meta(&core.level_meta());
    let features = core.server_features_packet();
    core.emit(ServerOutgoing::Broadcast(features));

    let sx = bx.to_string();
    let sy = by.to_string();
    let sz = bz.to_string();
    core.send_system(
        sender_id,
        crate::core::i18n::t_fmt("cmd.setspawn.success", &[&sx, &sy, &sz]),
    );
}

pub(super) fn cmd_give(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    if args.is_empty() {
        core.send_system(sender_id, "Usage: /give [player] <item> [count]");
        return;
    }
    let (target_id, item_arg, count_arg) = if let Some(pid) = core.find_player_id_by_name(args[0]) {
        if args.len() < 2 {
            core.send_system(sender_id, "Usage: /give <player> <item> [count]");
            return;
        }
        (pid, args[1], args.get(2).copied())
    } else {
        match sender_id {
            Some(sid) => (sid, args[0], args.get(1).copied()),
            None => {
                core.send_system(sender_id, format!("Player '{}' not found", args[0]));
                return;
            }
        }
    };

    let Some(block) = parse_block_id(item_arg) else {
        core.send_system(sender_id, format!("Unknown item: '{item_arg}'"));
        return;
    };
    let count = count_arg
        .and_then(|c| c.parse::<u8>().ok())
        .unwrap_or(1)
        .clamp(1, 64);
    let target_nick = core
        .players
        .get(&target_id)
        .map(|p| p.nickname.clone())
        .unwrap_or_default();

    let rem = if let Some(tp) = core.players.get_mut(&target_id) {
        super::inventory_auth::add_server_item(&mut tp.inventory, block, count, block.max_durability())
    } else {
        count
    };
    let _granted = count.saturating_sub(rem);
    super::inventory_auth::emit_inventory_sync(core, target_id);
    core.send_system(
        sender_id,
        format!("Gave {} [{}] to {}", count, block.name(), target_nick),
    );
}

pub(super) fn cmd_kick(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    caller_level: PermissionLevel,
    caller_name: &str,
    args: &[&str],
) {
    let Some(&target_name) = args.first() else {
        core.send_system(sender_id, "Usage: /kick <player> [reason]");
        return;
    };
    let Some(target_id) = core.find_player_id_by_name(target_name) else {
        core.send_system(sender_id, format!("Player '{target_name}' not found"));
        return;
    };
    let target = &core.players[&target_id];
    if target.is_host || target.permission_level > caller_level {
        core.send_system(sender_id, "You cannot kick a higher-privileged player or host.");
        return;
    }
    let reason = if args.len() > 1 {
        args[1..].join(" ")
    } else {
        format!("Kicked by {caller_name}")
    };
    let nick = target.nickname.clone();
    core.emit(ServerOutgoing::Kick {
        player_id: target_id,
        reason: reason.clone(),
    });
    core.send_system(sender_id, format!("Kicked {nick}: {reason}"));
}

pub(super) fn cmd_op_deop(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    caller_level: PermissionLevel,
    grant: bool,
    args: &[&str],
) {
    let Some(&target) = args.first() else {
        let name = if grant { "op" } else { "deop" };
        core.send_system(sender_id, format!("Usage: /{name} <player>{}", if grant { " [level]" } else { "" }));
        return;
    };
    let online = core.find_player_id_by_name(target).map(|id| {
        let p = &core.players[&id];
        (id, p.nickname.clone(), p.is_host, p.permission_level)
    });
    if !grant && online.as_ref().is_some_and(|(_, _, is_host, _)| *is_host) {
        core.send_system(sender_id, "The host cannot be de-opped.");
        return;
    }
    if let Some((_, _, _, cur_lvl)) = &online {
        if *cur_lvl > caller_level {
            core.send_system(sender_id, "You cannot modify a higher-privileged operator.");
            return;
        }
    }
    let display_name = online
        .as_ref()
        .map(|(_, n, _, _)| n.clone())
        .unwrap_or_else(|| target.to_string());

    let online_op_key = online
        .as_ref()
        .and_then(|(pid, _, _, _)| core.players.get(pid).and_then(|p| p.op_key));
    if grant && core.config.op_password_required {
        if let Some((pid, _, _, _)) = &online {
            if online_op_key.is_none() && core.ops.op_key_for(&display_name).is_none() {
                core.send_system(
                    sender_id,
                    format!(
                        "Cannot grant operator to {display_name}: they have no Player Password set. Ask them to enter a Player Password under their nickname in the Multiplayer menu and reconnect."
                    ),
                );
                core.send_system(
                    Some(*pid),
                    "An administrator tried to grant you operator status, but this server requires a Player Password. Set one under your nickname in the Multiplayer menu and reconnect.",
                );
                return;
            }
        }
    }

    let changed = if grant {
        let req_level = match args.get(1) {
            Some(raw) => match raw.parse::<u8>() {
                Ok(v) if (1..=4).contains(&v) => Some(PermissionLevel::from_u8(v).min(caller_level)),
                _ => {
                    core.send_system(sender_id, "Op level must be 1..=4.");
                    return;
                }
            },
            None => Some(core.config.op_permission_level.min(caller_level).max(PermissionLevel::Moderator)),
        };
        let granted = core.ops.grant_op(&display_name, req_level);
        if let Some(op_key) = online_op_key {
            core.ops.set_op_key(&display_name, op_key);
        }
        granted
    } else {
        core.ops.revoke_op(&display_name)
    };

    if let Some((pid, _, _, _)) = online {
        let new_level = core.ops.level_for(&display_name);
        if let Some(p) = core.players.get_mut(&pid) {
            p.permission_level = new_level;
            if !grant && !matches!(p.gamemode, 1 | 3) {
                p.allow_fly = false;
            }
        }
        core.send_permissions(pid);
        if changed {
            core.send_system(
                Some(pid),
                if grant && core.config.op_password_required && online_op_key.is_some() {
                    "You are now an operator. Your Player Password has been bound to this server."
                } else if grant {
                    "You are now an operator."
                } else {
                    "You are no longer an operator."
                },
            );
        }
    }

    let msg = match (changed, grant) {
        (true, true) if core.config.op_password_required && online.is_none() => {
            format!("Made {display_name} operator status (they will bind their Player Password on next login)")
        }
        (true, true) => format!("Made {display_name} operator status"),
        (true, false) => format!("Removed {display_name} operator status"),
        (false, true) => "Nothing changed. That player already has that operator level".to_string(),
        (false, false) => "Nothing changed. That player is not an operator".to_string(),
    };
    core.send_system(sender_id, msg);
}

pub(super) fn cmd_ban(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    caller_level: PermissionLevel,
    caller_name: &str,
    args: &[&str],
) {
    let Some(&target_name) = args.first() else {
        core.send_system(sender_id, crate::core::i18n::t("cmd.ban.usage"));
        return;
    };
    let online = core.find_player_id_by_name(target_name).map(|id| {
        let p = &core.players[&id];
        (id, p.nickname.clone(), p.is_host, p.permission_level)
    });
    if let Some((_, _, is_host, lvl)) = &online {
        if *is_host || *lvl > caller_level {
            core.send_system(sender_id, crate::core::i18n::t("cmd.ban.cannot_higher"));
            return;
        }
    }
    let display_name = online
        .as_ref()
        .map(|(_, n, _, _)| n.clone())
        .unwrap_or_else(|| target_name.to_string());
    let reason = if args.len() > 1 {
        args[1..].join(" ")
    } else {
        format!("Banned by {caller_name}")
    };
    let was_banned = core.bans.is_banned(&display_name).is_some();
    let _ = core.bans.ban_player(&display_name, &reason);
    if let Some((pid, _, _, _)) = online {
        core.emit(ServerOutgoing::Kick {
            player_id: pid,
            reason: reason.clone(),
        });
    }
    if !was_banned {
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.ban.banned", &[&display_name, &reason]),
        );
    } else {
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.ban.already", &[&display_name]),
        );
    }
}

pub(super) fn cmd_unban(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(&target_name) = args.first() else {
        core.send_system(sender_id, crate::core::i18n::t("cmd.unban.usage"));
        return;
    };
    if core.bans.unban_player(target_name) {
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.unban.unbanned", &[target_name]),
        );
    } else {
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.unban.not_banned", &[target_name]),
        );
    }
}

pub(super) fn cmd_banlist(core: &mut ServerCore, sender_id: Option<u32>) {
    let players: Vec<String> = core
        .bans
        .banned_players()
        .into_iter()
        .map(|(nick, reason)| {
            if reason.is_empty() {
                nick.to_string()
            } else {
                format!("{nick} ({reason})")
            }
        })
        .collect();
    let ips: Vec<String> = core
        .bans
        .banned_ips()
        .into_iter()
        .map(|(ip, reason)| {
            if reason.is_empty() {
                ip.to_string()
            } else {
                format!("{ip} ({reason})")
            }
        })
        .collect();
    if players.is_empty() && ips.is_empty() {
        core.send_system(sender_id, crate::core::i18n::t("cmd.banlist.empty"));
        return;
    }
    if !players.is_empty() {
        let count_s = players.len().to_string();
        let joined = players.join(", ");
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.banlist.players", &[&count_s, &joined]),
        );
    }
    if !ips.is_empty() {
        let count_s = ips.len().to_string();
        let joined = ips.join(", ");
        core.send_system(
            sender_id,
            crate::core::i18n::t_fmt("cmd.banlist.ips", &[&count_s, &joined]),
        );
    }
}
