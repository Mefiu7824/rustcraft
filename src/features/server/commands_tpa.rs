//! Essentials-style `/tpa`, `/tpahere`, `/tpaccept`, and `/tpdeny` teleport request handlers.
//! Enforces `allow-tpa-command`, 60-second request expiry, and emits clickable chat action prompts.

use super::commands_effects::teleport_player;
use super::core::ServerCore;

pub const TPA_TIMEOUT_SECS: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpaKind {
    ToTarget,
    Here,
}

#[derive(Clone, Copy, Debug)]
pub struct TpaRequest {
    pub requester_id: u32,
    pub target_id: u32,
    pub kind: TpaKind,
    pub expires_at: f64,
}

/// Removes expired TPA requests and notifies online participants.
pub(super) fn expire_tpa_requests(core: &mut ServerCore) {
    if core.tpa_requests.is_empty() {
        return;
    }
    let now = core.sim_time;
    let mut expired = Vec::new();
    core.tpa_requests.retain(|req| {
        if now >= req.expires_at {
            expired.push(*req);
            false
        } else {
            true
        }
    });
    for req in expired {
        let req_nick = core.players.get(&req.requester_id).map(|p| p.nickname.clone());
        let tgt_nick = core.players.get(&req.target_id).map(|p| p.nickname.clone());
        if let Some(tn) = tgt_nick {
            core.send_system(
                Some(req.requester_id),
                format!("Teleport request to {tn} expired."),
            );
        }
        if let Some(rn) = req_nick {
            core.send_system(
                Some(req.target_id),
                format!("Teleport request from {rn} expired."),
            );
        }
    }
}

pub(super) fn cmd_tpa(
    core: &mut ServerCore,
    sender_id: Option<u32>,
    args: &[&str],
    kind: TpaKind,
) {
    let usage = match kind {
        TpaKind::ToTarget => "Usage: /tpa <player>",
        TpaKind::Here => "Usage: /tpahere <player>",
    };
    let Some(sid) = sender_id else {
        core.send_system(None, usage);
        return;
    };
    if !core.config.allow_tpa_command {
        core.send_system(
            Some(sid),
            "Teleport requests (/tpa) are disabled on this server.",
        );
        return;
    }
    if args.len() != 1 {
        core.send_system(Some(sid), usage);
        return;
    }
    let Some((req_nick, req_dead)) = core
        .players
        .get(&sid)
        .map(|p| (p.nickname.clone(), p.is_dead))
    else {
        return;
    };
    if req_dead {
        core.send_system(Some(sid), "You must respawn before sending teleport requests.");
        return;
    }
    let Some(tid) = core.find_player_id_by_name(args[0]) else {
        core.send_system(Some(sid), format!("Player '{}' not found.", args[0]));
        return;
    };
    if tid == sid {
        core.send_system(Some(sid), "You cannot send a teleport request to yourself.");
        return;
    }
    let target_nick = core.players[&tid].nickname.clone();

    core.tpa_requests
        .retain(|r| !(r.requester_id == sid && r.target_id == tid));
    core.tpa_requests.push(TpaRequest {
        requester_id: sid,
        target_id: tid,
        kind,
        expires_at: core.sim_time + TPA_TIMEOUT_SECS,
    });

    core.send_system(
        Some(sid),
        format!(
            "Teleport request sent to {target_nick}. Expires in {} seconds.",
            TPA_TIMEOUT_SECS as u32
        ),
    );
    let prompt = match kind {
        TpaKind::ToTarget => format!("{req_nick} has requested to teleport to you."),
        TpaKind::Here => format!("{req_nick} has requested that you teleport to them."),
    };
    core.send_system(Some(tid), prompt);
    core.send_system(
        Some(tid),
        format!(
            "Click [[ACCEPT|/tpaccept {req_nick}]] or [[DENY|/tpdeny {req_nick}]] (or type /tpaccept / /tpdeny)."
        ),
    );
}

pub(super) fn cmd_tpaccept(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(sid) = sender_id else {
        core.send_system(None, "tpaccept must be run by a player.");
        return;
    };
    if !core.config.allow_tpa_command {
        core.send_system(
            Some(sid),
            "Teleport requests (/tpa) are disabled on this server.",
        );
        return;
    }
    expire_tpa_requests(core);

    let Some(req) = take_matching_request(core, sid, args.first().copied()) else {
        core.send_system(Some(sid), "You have no pending teleport requests.");
        return;
    };
    let (Some(req_p), Some(tgt_p)) = (
        core.players.get(&req.requester_id).cloned(),
        core.players.get(&req.target_id).cloned(),
    ) else {
        core.send_system(Some(sid), "That player is no longer online.");
        return;
    };
    if req_p.is_dead || tgt_p.is_dead {
        core.send_system(
            Some(sid),
            "Cannot complete teleport while a player is dead.",
        );
        return;
    }

    match req.kind {
        TpaKind::ToTarget => {
            teleport_player(core, req.requester_id, tgt_p.x, tgt_p.y, tgt_p.z, tgt_p.dimension);
            core.send_system(
                Some(req.requester_id),
                format!("Teleported to {}.", tgt_p.nickname),
            );
            core.send_system(
                Some(req.target_id),
                format!("Accepted teleport request from {}.", req_p.nickname),
            );
        }
        TpaKind::Here => {
            teleport_player(core, req.target_id, req_p.x, req_p.y, req_p.z, req_p.dimension);
            core.send_system(
                Some(req.target_id),
                format!("Teleported to {}.", req_p.nickname),
            );
            core.send_system(
                Some(req.requester_id),
                format!("{} accepted your /tpahere request.", tgt_p.nickname),
            );
        }
    }
}

pub(super) fn cmd_tpdeny(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    let Some(sid) = sender_id else {
        core.send_system(None, "tpdeny must be run by a player.");
        return;
    };
    if !core.config.allow_tpa_command {
        core.send_system(
            Some(sid),
            "Teleport requests (/tpa) are disabled on this server.",
        );
        return;
    }
    expire_tpa_requests(core);

    let Some(req) = take_matching_request(core, sid, args.first().copied()) else {
        core.send_system(Some(sid), "You have no pending teleport requests.");
        return;
    };
    let req_nick = core
        .players
        .get(&req.requester_id)
        .map_or_else(|| "Player".to_string(), |p| p.nickname.clone());
    let tgt_nick = core
        .players
        .get(&req.target_id)
        .map_or_else(|| "Player".to_string(), |p| p.nickname.clone());

    core.send_system(
        Some(req.target_id),
        format!("Denied teleport request from {req_nick}."),
    );
    core.send_system(
        Some(req.requester_id),
        format!("{tgt_nick} denied your teleport request."),
    );
}

fn take_matching_request(
    core: &mut ServerCore,
    target_id: u32,
    requester_filter: Option<&str>,
) -> Option<TpaRequest> {
    let idx = if let Some(filter) = requester_filter {
        let filter_id = core.find_player_id_by_name(filter)?;
        core.tpa_requests
            .iter()
            .rposition(|r| r.target_id == target_id && r.requester_id == filter_id)?
    } else {
        core.tpa_requests
            .iter()
            .rposition(|r| r.target_id == target_id)?
    };
    Some(core.tpa_requests.remove(idx))
}

#[cfg(test)]
mod tests {
    use crate::features::net::protocol::ServerPacket;
    use crate::features::server::{
        OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
    };

    fn test_core(allow_tpa: bool) -> ServerCore {
        let cfg = ServerCoreConfig {
            allow_tpa_command: allow_tpa,
            allow_back_command: true,
            spawn_protection: 0,
            ..ServerCoreConfig::default()
        };
        let mut core = ServerCore::new(
            cfg,
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        );
        core.add_player(1, "Alex".into(), Some(0), false, (10.0, 50.0, 10.0), 0);
        core.add_player(2, "Steve".into(), Some(0), false, (120.0, 40.0, -60.0), 1);
        core.drain_outgoing();
        core
    }

    fn player_messages(out: &[ServerOutgoing], pid: u32) -> Vec<String> {
        out.iter()
            .filter_map(|ev| match ev {
                ServerOutgoing::ToPlayer(
                    id,
                    ServerPacket::ChatMessage {
                        text,
                        is_system: true,
                        ..
                    },
                ) if *id == pid => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn tpa_commands_are_disabled_by_default() {
        let mut core = test_core(false);
        core.execute_command(Some(1), "/tpa Steve");
        assert!(player_messages(&core.drain_outgoing(), 1)
            .iter()
            .any(|m| m.contains("disabled")));
        assert!(core.tpa_requests.is_empty());

        core.execute_command(Some(2), "/tpahere Alex");
        assert!(player_messages(&core.drain_outgoing(), 2)
            .iter()
            .any(|m| m.contains("disabled")));

        core.execute_command(Some(2), "/tpaccept");
        assert!(player_messages(&core.drain_outgoing(), 2)
            .iter()
            .any(|m| m.contains("disabled")));

        core.execute_command(Some(2), "/tpdeny");
        assert!(player_messages(&core.drain_outgoing(), 2)
            .iter()
            .any(|m| m.contains("disabled")));
    }

    #[test]
    fn tpa_sends_clickable_buttons_accept_teleports_and_records_back() {
        let mut core = test_core(true);
        core.execute_command(Some(1), "/tpa Steve");
        let out = core.drain_outgoing();
        let steve_msgs = player_messages(&out, 2);
        assert!(steve_msgs
            .iter()
            .any(|m| m.contains("[[ACCEPT|/tpaccept Alex]]") && m.contains("[[DENY|/tpdeny Alex]]")));

        core.execute_command(Some(2), "/tpaccept Alex");
        let acc_out = core.drain_outgoing();
        assert!(acc_out.iter().any(|ev| matches!(
            ev,
            ServerOutgoing::ToPlayer(
                1,
                ServerPacket::Teleport { x, y, z, dimension: 1, .. }
            ) if (*x - 120.0).abs() < 1e-4 && (*y - 40.0).abs() < 1e-4 && (*z + 60.0).abs() < 1e-4
        )));
        assert_eq!(core.players[&1].dimension, 1);
        assert_eq!(core.players[&1].last_back_location, Some((10.0, 50.0, 10.0, 0)));
    }

    #[test]
    fn tpahere_teleports_target_to_requester_on_accept() {
        let mut core = test_core(true);
        core.execute_command(Some(1), "/tpahere Steve");
        core.drain_outgoing();

        core.execute_command(Some(2), "/tpyes");
        let out = core.drain_outgoing();
        assert!(out.iter().any(|ev| matches!(
            ev,
            ServerOutgoing::ToPlayer(
                2,
                ServerPacket::Teleport { x, y, z, dimension: 0, .. }
            ) if (*x - 10.0).abs() < 1e-4 && (*y - 50.0).abs() < 1e-4 && (*z - 10.0).abs() < 1e-4
        )));
        assert_eq!(core.players[&2].dimension, 0);
        assert_eq!(core.players[&2].last_back_location, Some((120.0, 40.0, -60.0, 1)));
    }

    #[test]
    fn tpdeny_cancels_request_without_teleporting() {
        let mut core = test_core(true);
        core.execute_command(Some(1), "/tpa Steve");
        core.drain_outgoing();

        core.execute_command(Some(2), "/tpno");
        let out = core.drain_outgoing();
        assert!(!out.iter().any(|ev| matches!(
            ev,
            ServerOutgoing::ToPlayer(_, ServerPacket::Teleport { .. })
        )));
        assert!(player_messages(&out, 1).iter().any(|m| m.contains("denied")));
        assert!(core.tpa_requests.is_empty());
    }

    #[test]
    fn tpa_request_expires_after_60_seconds_and_cleans_up_on_disconnect() {
        let mut core = test_core(true);
        core.execute_command(Some(1), "/tpa Steve");
        assert_eq!(core.tpa_requests.len(), 1);
        core.drain_outgoing();

        core.tick(61.0);
        assert!(core.tpa_requests.is_empty());
        let exp_out = core.drain_outgoing();
        assert!(player_messages(&exp_out, 1).iter().any(|m| m.contains("expired")));
        assert!(player_messages(&exp_out, 2).iter().any(|m| m.contains("expired")));

        core.execute_command(Some(2), "/tpaccept");
        assert!(player_messages(&core.drain_outgoing(), 2)
            .iter()
            .any(|m| m.contains("no pending")));

        // Disconnect cleanup
        core.execute_command(Some(1), "/tpa Steve");
        assert_eq!(core.tpa_requests.len(), 1);
        core.remove_player(1);
        assert!(core.tpa_requests.is_empty());
    }
}
