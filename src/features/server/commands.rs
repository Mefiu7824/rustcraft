//! Ujednolicony dyspozytor komend czatu oraz konsoli dla `ServerCore`.

use crate::core::i18n::{t, t_fmt};
use crate::features::net::protocol::ServerPacket;

use super::command_help::{format_command_help, format_help_summary};
use super::command_parse::parse_time_value;
use super::commands_admin::{
    cmd_ban, cmd_banlist, cmd_fly, cmd_gamemode, cmd_give, cmd_god, cmd_kick, cmd_op_deop,
    cmd_perms, cmd_setspawn, cmd_unban,
};
use super::commands_effects::{cmd_back, cmd_player_effect, cmd_spawnmob, cmd_tp, teleport_player};
use super::commands_tpa::{cmd_tpa, cmd_tpaccept, cmd_tpdeny, TpaKind};
use super::commands_locate::cmd_locate;
use super::commands_mod::execute_mod_command_server;
use super::core::{ServerCore, ServerOutgoing};
use super::permissions::{command_required_level, PermissionLevel};

pub(super) fn execute_command(core: &mut ServerCore, sender_id: Option<u32>, raw_line: &str) {
    let trimmed = raw_line.trim().trim_start_matches('/');
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.is_empty() {
        return;
    }

    let command = parts[0].to_ascii_lowercase();
    let args = &parts[1..];
    let (caller_level, caller_name) = match sender_id {
        Some(id) => core
            .players
            .get(&id)
            .map(|p| (p.permission_level, p.nickname.clone()))
            .unwrap_or((PermissionLevel::Player, "Player".to_string())),
        None => (PermissionLevel::Owner, "Console".to_string()),
    };

    let mut cmd_event = super::api::ServerEvent::PlayerCommand(super::api::PlayerCommandEvent {
        sender_id,
        command: command.clone(),
        args: args.iter().map(|s| (*s).to_string()).collect(),
        raw: trimmed.to_string(),
        cancelled: false,
    });
    if !core.dispatch_event(&mut cmd_event) {
        return;
    }

    if let Some(script_cmd) = core.api.commands.resolve_cloned(&command) {
        if script_cmd.player_only && sender_id.is_none() {
            core.send_system(sender_id, "This command can only be executed by a player.");
            return;
        }
        if caller_level < script_cmd.permission {
            core.send_system(sender_id, "You do not have permission to use this command.");
            return;
        }
        if core.api_call_depth >= super::api::MAX_SCRIPT_DEPTH {
            crate::server_warn!(
                "[API] Max script re-entrancy depth ({}) reached while running command /{}",
                super::api::MAX_SCRIPT_DEPTH,
                script_cmd.name
            );
            return;
        }
        let ctx = super::api::ScriptCommandContext {
            sender_id,
            sender_name: caller_name,
            permission_level: caller_level,
            command: script_cmd.name.clone(),
            args: args.iter().map(|s| (*s).to_string()).collect(),
        };
        core.api_call_depth += 1;
        (script_cmd.handler)(core, &ctx);
        core.api_call_depth = core.api_call_depth.saturating_sub(1);
        return;
    }

    let required = command_required_level(&command, args, core.config.allow_spawn_command);
    if caller_level < required {
        core.send_system(sender_id, "You do not have permission to use this command.");
        return;
    }

    match command.as_str() {
        "help" | "?" => {
            if let Some(&query) = args.first() {
                if let Some(lines) = core.api.commands.format_command_help(query) {
                    for line in lines {
                        core.send_system(sender_id, line);
                    }
                } else {
                    match format_command_help(query, core.config.allow_spawn_command) {
                        Ok(lines) => {
                            for line in lines {
                                core.send_system(sender_id, line);
                            }
                        }
                        Err(err) => core.send_system(sender_id, err),
                    }
                }
            } else {
                for line in format_help_summary(
                    caller_level,
                    core.config.allow_spawn_command,
                    core.config.allow_back_command,
                    core.config.allow_tpa_command,
                ) {
                    core.send_system(sender_id, line);
                }
                if let Some(custom_line) = core.api.commands.format_help_summary_line(caller_level)
                {
                    core.send_system(sender_id, custom_line);
                }
            }
        }
        "list" => {
            if sender_id.is_some() {
                let mut names: Vec<String> = core
                    .players
                    .values()
                    .map(|p| format!("{} ({}ms)", p.nickname, p.ping_ms))
                    .collect();
                names.sort();
                core.send_system(
                    sender_id,
                    format!(
                        "Online ({}/{}): {}",
                        core.players.len(),
                        core.config.max_players,
                        names.join(", ")
                    ),
                );
            } else {
                core.send_system(
                    None,
                    format!("Connected Players ({}/{}):", core.players.len(), core.config.max_players),
                );
                let lines: Vec<String> = core
                    .players
                    .values()
                    .map(|p| {
                        format!(
                            "  - {} (ID: {}, Pos: ({:.1}, {:.1}, {:.1}), Dim: {}, GM: {}, Ping: {}ms)",
                            p.nickname, p.id, p.x, p.y, p.z, p.dimension, p.gamemode, p.ping_ms
                        )
                    })
                    .collect();
                for line in lines {
                    core.send_system(None, line);
                }
            }
        }
        "say" => {
            if args.is_empty() {
                core.send_system(sender_id, "Usage: /say <message>");
            } else {
                let msg = args.join(" ");
                core.emit(ServerOutgoing::ConsoleLog(format!("[SERVER SAY] {msg}")));
                core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
                    sender: "[Server]".to_string(),
                    text: msg,
                    is_system: true,
                }));
            }
        }
        "tell" | "w" | "msg" => {
            if args.len() < 2 {
                core.send_system(sender_id, t("cmd.msg.usage"));
                return;
            }
            let whisper = args[1..].join(" ");
            if let Some(target_id) = core.find_player_id_by_name(args[0]) {
                if Some(target_id) == sender_id {
                    core.send_system(sender_id, t("cmd.msg.self_error"));
                    return;
                }
                let target_nick = core.players[&target_id].nickname.clone();
                core.emit(ServerOutgoing::ToPlayer(
                    target_id,
                    ServerPacket::ChatMessage {
                        sender: format!("{caller_name} -> you"),
                        text: whisper.clone(),
                        is_system: sender_id.is_none(),
                    },
                ));
                if let Some(sid) = sender_id {
                    core.emit(ServerOutgoing::ToPlayer(
                        sid,
                        ServerPacket::ChatMessage {
                            sender: format!("you -> {target_nick}"),
                            text: whisper.clone(),
                            is_system: false,
                        },
                    ));
                    core.emit(ServerOutgoing::ConsoleLog(format!(
                        "[WHISPER] {caller_name} -> {target_nick}: {whisper}"
                    )));
                } else {
                    core.send_system(None, format!("Whispered to {target_nick}: {whisper}"));
                }
            } else {
                core.send_system(sender_id, t_fmt("cmd.msg.not_found", &[args[0]]));
            }
        }
        "tps" => core.send_system(
            sender_id,
            format!("Server TPS: {:.1} / 20.0 | MSPT: {:.2} ms", core.tps, core.mspt),
        ),
        "status" => {
            let secs = core.uptime_secs;
            core.send_system(
                sender_id,
                format!(
                    "Status: TPS {:.1} | Uptime {:02}:{:02}:{:02} | Players {}/{} | Modified Blocks {} | Time {:.1}s",
                    core.tps,
                    secs / 3600,
                    (secs % 3600) / 60,
                    secs % 60,
                    core.players.len(),
                    core.config.max_players,
                    core.modified_block_count,
                    core.time_of_day
                ),
            );
        }
        "seed" => core.send_system(sender_id, format!("World Seed: {}", core.config.level_seed)),
        "perms" => cmd_perms(core, sender_id, args),
        "gamemode" | "gm" => cmd_gamemode(core, sender_id, args),
        "fly" => cmd_fly(core, sender_id, args),
        "god" => cmd_god(core, sender_id, args),
        "setspawn" => cmd_setspawn(core, sender_id, args),
        "give" => cmd_give(core, sender_id, args),
        "tp" | "teleport" => cmd_tp(core, sender_id, args),
        "heal" | "kill" | "clear" | "effect" => cmd_player_effect(core, sender_id, &command, args),
        "spawnmob" => cmd_spawnmob(core, sender_id, args),
        "kick" => cmd_kick(core, sender_id, caller_level, &caller_name, args),
        "ban" => cmd_ban(core, sender_id, caller_level, &caller_name, args),
        "unban" | "pardon" => cmd_unban(core, sender_id, args),
        "banlist" => cmd_banlist(core, sender_id),
        "op" => cmd_op_deop(core, sender_id, caller_level, true, args),
        "deop" => cmd_op_deop(core, sender_id, caller_level, false, args),
        "spawn" => {
            let Some(sid) = sender_id else {
                core.send_system(None, "spawn must be run by a player.");
                return;
            };
            let (sx, sy, sz) = core.config.spawn_pos;
            teleport_player(core, sid, sx, sy, sz, 0);
            core.send_system(Some(sid), "Teleported to spawn point");
        }
        "back" => cmd_back(core, sender_id),
        "tpa" => cmd_tpa(core, sender_id, args, TpaKind::ToTarget),
        "tpahere" => cmd_tpa(core, sender_id, args, TpaKind::Here),
        "tpaccept" | "tpyes" => cmd_tpaccept(core, sender_id, args),
        "tpdeny" | "tpno" => cmd_tpdeny(core, sender_id, args),
        "time" => cmd_time(core, sender_id, &caller_name, args),
        "weather" => cmd_weather(core, sender_id, args),
        "locate" => cmd_locate(core, sender_id, args),
        "save-all" => {
            if let Err(err) = core.save_world() {
                crate::server_error!("[SERVER] /save-all failed: {}", err);
                core.send_system(sender_id, format!("Save failed: {err}"));
            } else {
                core.emit(ServerOutgoing::RequestSaveAll);
                core.send_system(sender_id, "Saved player and world state.");
            }
        }
        "script" => cmd_script(core, sender_id, args),
        "stop" | "exit" | "quit" => {
            core.send_system(sender_id, "Initiating server shutdown...");
            core.emit(ServerOutgoing::RequestShutdown);
        }
        unknown => {
            if let Some(cmd_def) = crate::features::modding::find_mod_command(unknown) {
                execute_mod_command_server(core, sender_id, caller_level, &cmd_def);
            } else {
                core.send_system(
                    sender_id,
                    format!("Unknown command: /{unknown}. Type /help for a list of commands."),
                );
            }
        }
    }
}

fn cmd_time(core: &mut ServerCore, sender_id: Option<u32>, caller_name: &str, args: &[&str]) {
    if args.first().is_some_and(|a| a.eq_ignore_ascii_case("query")) {
        let ticks = (core.time_of_day / 480.0 * 24_000.0).round() as u32;
        core.send_system(sender_id, format!("The time is {ticks} ticks"));
        return;
    }
    let raw = match args {
        [v] if !v.eq_ignore_ascii_case("set") => Some(*v),
        [s, v] if s.eq_ignore_ascii_case("set") => Some(*v),
        _ => None,
    };
    if let Some(value) = raw.and_then(parse_time_value) {
        core.time_of_day = value;
        core.emit(ServerOutgoing::Broadcast(ServerPacket::TimeSync {
            time_of_day: value,
        }));
        core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
            sender: "Server".to_string(),
            text: format!(
                "{caller_name} set the time to {:.0} ticks",
                value / 480.0 * 24_000.0
            ),
            is_system: true,
        }));
    } else {
        core.send_system(sender_id, "Usage: /time set <day|noon|night|midnight|number>");
    }
}

fn cmd_weather(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    if sub == "query" {
        let name = match core.weather_type {
            1 => "rain",
            2 => "thunder",
            _ => "clear",
        };
        core.send_system(
            sender_id,
            format!("The weather is currently {name} ({:.0}s remaining)", core.weather_timer),
        );
        return;
    }
    let dur = args.get(1).and_then(|s| s.parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.0);
    let (wtype, default_dur, label) = match sub.as_str() {
        "clear" => (0u8, 600.0, "clear"),
        "rain" => (1u8, 360.0, "rain"),
        "thunder" | "thunderstorm" => (2u8, 240.0, "thunder"),
        _ => {
            core.send_system(sender_id, "Usage: /weather <clear|rain|thunder|query> [duration]");
            return;
        }
    };
    let timer = dur.unwrap_or(default_dur);
    let wt = match wtype {
        1 => crate::features::world::WeatherType::Rain,
        2 => crate::features::world::WeatherType::Thunder,
        _ => crate::features::world::WeatherType::Clear,
    };
    core.sim.weather.set_weather(wt, Some(timer));
    core.weather_type = wtype;
    core.weather_timer = core.sim.weather.timer;
    let weather = core.sim.weather_snapshot();
    core.emit(ServerOutgoing::Broadcast(ServerPacket::WeatherSync { weather }));
    core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
        sender: "Server".to_string(),
        text: format!("Weather set to {label} ({timer:.0}s)"),
        is_system: true,
    }));
}

fn cmd_script(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    match sub.as_str() {
        "list" | "" => {
            let summaries = core
                .scripts
                .as_ref()
                .map(|h| h.list_summaries())
                .unwrap_or_default();
            if summaries.is_empty() {
                core.send_system(sender_id, "Loaded scripts (0): none.");
                return;
            }
            core.send_system(sender_id, format!("Loaded scripts ({}):", summaries.len()));
            for s in summaries {
                core.send_system(
                    sender_id,
                    format!(
                        "  - {} v{} [{} | {}] mem={}KB timers={} coros={} faults={}",
                        s.id,
                        s.version,
                        s.kind.label(),
                        s.status.label(),
                        s.memory_bytes / 1024,
                        s.active_timers,
                        s.active_coros,
                        s.fault_count
                    ),
                );
            }
        }
        "info" => {
            let Some(&id) = args.get(1) else {
                core.send_system(sender_id, "Usage: /script info <id>");
                return;
            };
            let info = core.scripts.as_ref().and_then(|h| h.plugin_info(id));
            let Some(s) = info else {
                core.send_system(sender_id, format!("Script '{}' not found.", id));
                return;
            };
            core.send_system(
                sender_id,
                format!(
                    "{} ({}) v{} [{} | {}]",
                    s.name,
                    s.id,
                    s.version,
                    s.kind.label(),
                    s.status.label()
                ),
            );
            if !s.description.is_empty() {
                core.send_system(sender_id, format!("Description: {}", s.description));
            }
            core.send_system(
                sender_id,
                format!(
                    "Memory: {}KB / {}KB | Timers: {} | Coroutines: {} | Faults: {}",
                    s.memory_bytes / 1024,
                    s.memory_limit / 1024,
                    s.active_timers,
                    s.active_coros,
                    s.fault_count
                ),
            );
            if let Some(err) = s.last_error {
                core.send_system(sender_id, format!("Last error: {}", err));
            }
        }
        "reload" => {
            let Some(host) = core.scripts.take() else {
                core.send_system(sender_id, "Scripting host is unavailable.");
                return;
            };
            if let Some(&id) = args.get(1) {
                let (host, res) =
                    crate::features::scripting::ScriptHost::reload_plugin(host, core, id);
                core.scripts = Some(host);
                match res {
                    Ok(reloaded) => {
                        core.send_system(sender_id, format!("Reloaded script '{}'.", reloaded));
                    }
                    Err(e) => {
                        core.send_system(sender_id, format!("Failed to reload '{}': {}", id, e));
                    }
                }
            } else {
                let (host, count, errors) =
                    crate::features::scripting::ScriptHost::reload_all(host, core);
                core.scripts = Some(host);
                core.send_system(
                    sender_id,
                    format!("Reloaded {} script(s) ({} error(s)).", count, errors.len()),
                );
                for e in errors {
                    core.send_system(sender_id, format!("  error: {}", e));
                }
            }
        }
        "enable" | "disable" => {
            let Some(&id) = args.get(1) else {
                core.send_system(sender_id, format!("Usage: /script {sub} <id>"));
                return;
            };
            let enable = sub == "enable";
            let Some(host) = core.scripts.take() else {
                core.send_system(sender_id, "Scripting host is unavailable.");
                return;
            };
            let (host, res) =
                crate::features::scripting::ScriptHost::set_enabled(host, core, id, enable);
            core.scripts = Some(host);
            match res {
                Ok(()) => core.send_system(
                    sender_id,
                    format!(
                        "Script '{}' {}.",
                        id,
                        if enable { "enabled" } else { "disabled" }
                    ),
                ),
                Err(e) => core.send_system(sender_id, format!("Failed: {}", e)),
            }
        }
        "profile" => {
            let Some(host) = core.scripts.as_mut() else {
                core.send_system(sender_id, "Scripting host is unavailable.");
                return;
            };
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("reset") | Some("clear") => {
                    host.profiler.reset();
                    core.send_system(sender_id, "Script profiler counters reset.");
                }
                Some(raw) => {
                    if let Ok(secs) = raw.parse::<f64>() {
                        let clamped = secs.clamp(1.0, 300.0);
                        host.profiler.start_window(clamped);
                        core.send_system(
                            sender_id,
                            format!(
                                "Started script profile capture for {clamped:.0}s. Run /script profile to view."
                            ),
                        );
                    } else {
                        core.send_system(sender_id, "Usage: /script profile [reset|<seconds>]");
                    }
                }
                None => {
                    let lines = host.profiler.format_report(15);
                    for line in lines {
                        core.send_system(sender_id, line);
                    }
                }
            }
        }
        "types" => {
            let out_path = if let Some(&raw) = args.get(1) {
                let normalized = raw.trim().trim_start_matches("./");
                let valid = !normalized.is_empty()
                    && !normalized.contains("..")
                    && !normalized.starts_with('/')
                    && !normalized.contains('\\')
                    && !normalized.contains(':')
                    && normalized.starts_with("types/")
                    && normalized.ends_with(".lua");
                if !valid {
                    core.send_system(
                        sender_id,
                        "Invalid path: must be a relative .lua file inside types/ (e.g. types/rustcraft_api.lua).",
                    );
                    return;
                }
                std::path::PathBuf::from(normalized)
            } else {
                std::path::PathBuf::from("types/rustcraft_api.lua")
            };
            match crate::features::scripting::write_luals_definitions(&out_path) {
                Ok(lines) => core.send_system(
                    sender_id,
                    format!(
                        "Wrote LuaLS API definitions ({lines} lines) to {}.",
                        out_path.display()
                    ),
                ),
                Err(e) => core.send_system(sender_id, format!("Failed to write LuaLS types: {e}")),
            }
        }
        _ => core.send_system(
            sender_id,
            "Usage: /script <list|info <id>|reload [id]|enable <id>|disable <id>|profile [reset|secs]|types [path]>",
        ),
    }
}
