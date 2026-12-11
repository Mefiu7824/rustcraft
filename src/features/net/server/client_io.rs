//! Warstwa transportowa TCP serwera: dekodowanie ramek, limit pakietów, HTTP health check i handshake.
//! Cała logika gry i walidacja pakietów żyje w `ServerCore` (`on_player_join`, `handle_client_packet`).

use std::collections::{HashMap, HashSet};
use std::io::Read;

use crate::features::net::protocol::*;
use crate::features::server::op_auth::{random_bytes_16, verify_op_proof};
use crate::features::server::{PermissionLevel, ServerCore};

use super::config::{
    is_valid_nickname, load_player_achievements, load_player_data, ConnectedClient, PendingOpAuth,
    ServerConfig,
};

const MAX_READ_BYTES_PER_TICK: usize = 256 * 1024;
const AUTH_MAX_FAILURES: u32 = 5;
const AUTH_LOCKOUT_SECS: f64 = 60.0;

fn auth_rate_limit_key(ip: std::net::IpAddr, nickname: &str, relay_loopback: bool) -> String {
    let nick = nickname.trim().to_ascii_lowercase();
    if relay_loopback {
        format!("nick:{nick}")
    } else {
        format!("ip:{ip}:{nick}")
    }
}

fn is_auth_rate_limited(core: &mut ServerCore, key: &str) -> bool {
    let now = crate::platform::system::monotonic_seconds();
    if let Some(&(count, window_start)) = core.auth_failures.get(key) {
        if now - window_start >= AUTH_LOCKOUT_SECS {
            core.auth_failures.remove(key);
            return false;
        }
        return count >= AUTH_MAX_FAILURES;
    }
    false
}

fn record_auth_failure(core: &mut ServerCore, key: String) {
    let now = crate::platform::system::monotonic_seconds();
    let entry = core.auth_failures.entry(key).or_insert((0, now));
    if now - entry.1 >= AUTH_LOCKOUT_SECS {
        *entry = (1, now);
    } else {
        entry.0 = entry.0.saturating_add(1);
    }
}

pub(super) struct TickClientInputs {
    pub(super) disconnected_clients: Vec<(u32, String)>,
    pub(super) broadcast_packets: Vec<ServerPacket>,
}

pub(super) fn read_client_packets(
    clients: &mut HashMap<u32, ConnectedClient>,
    core: &mut ServerCore,
    config: &ServerConfig,
    embedded: bool,
    embedded_host_id: &mut Option<u32>,
    active_server_mods: &[ModSyncEntry],
) -> TickClientInputs {
    let mut out = TickClientInputs {
        disconnected_clients: Vec::new(),
        broadcast_packets: Vec::new(),
    };
    let mut authenticated_count = clients.values().filter(|c| c.authenticated).count();
    let mut authenticated_nicks: HashSet<String> = clients
        .values()
        .filter(|c| c.authenticated)
        .map(|c| c.nickname.to_lowercase())
        .collect();

    let client_ids: Vec<u32> = clients.keys().copied().collect();
    for id in client_ids {
        if clients.get(&id).is_some_and(|c| {
            !c.authenticated && c.accepted_at.elapsed() >= std::time::Duration::from_secs(5)
        }) {
            out.disconnected_clients.push((id, "Handshake timeout".to_string()));
            continue;
        }
        let client = clients.get_mut(&id).unwrap();
        if !client.flush_outgoing() {
            out.disconnected_clients.push((id, "Network write failed".to_string()));
            continue;
        }
        let mut buf = [0u8; 4096];
        let mut total_read = 0usize;
        let mut read_failed = false;
        while total_read < MAX_READ_BYTES_PER_TICK {
            match client.stream.read(&mut buf) {
                Ok(0) => {
                    out.disconnected_clients.push((id, "Connection closed by remote host".to_string()));
                    read_failed = true;
                    break;
                }
                Ok(n) => {
                    client.rx_buffer.extend_from_slice(&buf[..n]);
                    total_read += n;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    out.disconnected_clients.push((id, format!("I/O Error: {}", e)));
                    read_failed = true;
                    break;
                }
            }
        }
        if read_failed || client.rx_buffer.is_empty() {
            continue;
        }
        if !client.authenticated
            && (client.rx_buffer.starts_with(b"GET ") || client.rx_buffer.starts_with(b"HEAD "))
        {
            handle_http_health(id, client, config, authenticated_count, &mut out);
            continue;
        }
        let raw_packets = match extract_packets(&mut client.rx_buffer) {
            Ok(packets) => packets,
            Err(err) => {
                crate::server_warn!(
                    "[NETWORK] Invalid packet frame from '{}' (ID {}, {}): {}",
                    client.nickname,
                    id,
                    client.addr,
                    err
                );
                out.disconnected_clients.push((id, format!("Invalid packet frame: {err}")));
                continue;
            }
        };
        for raw in raw_packets {
            if config.anticheat.enabled
                && !client.record_packet_with_limit(config.anticheat.max_packets_per_second)
            {
                crate::server_warn!(
                    "[PLAYER] Disconnecting '{}' (ID {}, {}): packet rate limit exceeded",
                    client.nickname,
                    id,
                    client.addr
                );
                out.disconnected_clients.push((id, "Packet rate limit exceeded".to_string()));
                break;
            }
            match ClientPacket::deserialize(&raw) {
                Ok(ClientPacket::StatusRequest) => {
                    let _ = client.send_packet(&ServerPacket::StatusResponse {
                        motd: super::properties::sanitize_motd(&config.motd),
                        player_count: authenticated_count as u32,
                        max_players: config.max_players as u32,
                        protocol_version: PROTOCOL_VERSION,
                    });
                    let _ = client.flush_outgoing();
                    out.disconnected_clients
                        .push((id, "Status ping".to_string()));
                    break;
                }
                Ok(ClientPacket::Handshake {
                    protocol_version,
                    nickname,
                    platform,
                    client_version,
                    connection_type,
                }) => {
                    if !handle_handshake(
                        id,
                        client,
                        core,
                        config,
                        embedded,
                        embedded_host_id,
                        active_server_mods,
                        protocol_version,
                        nickname,
                        platform,
                        client_version,
                        connection_type,
                        &mut authenticated_count,
                        &mut authenticated_nicks,
                        &mut out,
                    ) {
                        break;
                    }
                }
                Ok(ClientPacket::OpAuthResponse {
                    has_password,
                    payload,
                }) => {
                    if !handle_op_auth_response(
                        id,
                        client,
                        core,
                        config,
                        embedded,
                        embedded_host_id,
                        active_server_mods,
                        has_password,
                        payload,
                        &mut authenticated_count,
                        &mut authenticated_nicks,
                        &mut out,
                    ) {
                        break;
                    }
                }
                Ok(ClientPacket::Ping { seq }) => {
                    let _ = client.send_packet(&ServerPacket::Pong { seq });
                }
                Ok(ClientPacket::Pong { seq }) => {
                    if client.pending_ping_seq == Some(seq) {
                        client.ping_ms = client
                            .last_ping_sent
                            .elapsed()
                            .as_millis()
                            .clamp(1, u32::MAX as u128) as u32;
                        client.pending_ping_seq = None;
                        core.set_player_ping(id, client.ping_ms);
                    }
                }
                Ok(ClientPacket::Disconnect { reason }) => {
                    out.disconnected_clients.push((id, reason));
                    break;
                }
                Ok(packet) => {
                    if !client.authenticated {
                        crate::server_warn!(
                            "[NETWORK] Unauthenticated packet from {} (ID {}): Login required",
                            client.addr,
                            id
                        );
                        out.disconnected_clients.push((id, "Login required".to_string()));
                        break;
                    }
                    if let ClientPacket::ChatMessage { ref text } = packet {
                        if text.chars().count() <= 256 && !text.chars().any(char::is_control) {
                            if client
                                .last_chat_at
                                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(750))
                            {
                                crate::server_warn!(
                                    "[PLAYER] Chat rate limit exceeded by '{}' (ID {})",
                                    client.nickname,
                                    id
                                );
                                core.send_system(
                                    Some(id),
                                    "Please wait before sending another chat message.",
                                );
                                continue;
                            }
                            client.last_chat_at = Some(std::time::Instant::now());
                        }
                    }
                    if let Err(err) = core.handle_client_packet(
                        id,
                        packet,
                        None,
                        client.addr.ip().is_loopback(),
                    ) {
                        crate::server_warn!(
                            "[NETWORK] Packet error from '{}' (ID {}, {}): {}",
                            client.nickname,
                            id,
                            client.addr,
                            err
                        );
                        out.disconnected_clients.push((id, err.to_string()));
                        break;
                    }
                }
                Err(err) => {
                    crate::server_error!("[SERVER] Corrupted packet from ID {}: {}", id, err);
                    out.disconnected_clients.push((id, format!("Invalid packet: {err}")));
                    break;
                }
            }
        }
    }
    out
}

fn handle_http_health(
    id: u32,
    client: &mut ConnectedClient,
    config: &ServerConfig,
    authenticated_count: usize,
    out: &mut TickClientInputs,
) {
    let complete = client.rx_buffer.windows(4).any(|w| w == b"\r\n\r\n")
        || client.rx_buffer.windows(2).any(|w| w == b"\n\n");
    if !complete {
        if client.rx_buffer.len() > 8192 {
            out.disconnected_clients.push((id, "HTTP health header too large".to_string()));
        }
        return;
    }
    let req = String::from_utf8_lossy(&client.rx_buffer);
    let mut parts = req.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let path = parts.next().unwrap_or("/");
    let body = format!(
        "{{\"status\":\"ok\",\"service\":\"rustcraft-server\",\"motd\":\"{}\",\"players\":{},\"max_players\":{},\"difficulty\":\"{}\"}}\n",
        crate::features::net::websocket::escape_json_str(&config.motd),
        authenticated_count,
        config.max_players,
        crate::features::net::websocket::escape_json_str(&config.difficulty),
    );
    let response = crate::features::net::websocket::format_http_health_response(method, path, &body);
    client.tx_buffer.extend_from_slice(&response);
    let _ = client.flush_outgoing();
    out.disconnected_clients.push((id, "HTTP health check".to_string()));
}

/// Sanitizes untrusted handshake metadata (`version`, `platform`, `connection`) before storing/logging.
pub(super) fn sanitize_client_meta(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars));
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        out.push(ch);
        if out.chars().count() >= max_chars {
            break;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn format_client_login_log(
    nickname: &str,
    id: u32,
    addr: std::net::SocketAddr,
    client_version: &str,
    platform: &str,
    connection_type: &str,
    permission_level: u8,
    gamemode: u8,
) -> String {
    format!(
        "[SERVER] Player '{}' (ID {}) logged in from {} (version={}, platform={}, connection={}, perm={}, gm={})",
        nickname, id, addr, client_version, platform, connection_type, permission_level, gamemode
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_handshake(
    id: u32,
    client: &mut ConnectedClient,
    core: &mut ServerCore,
    config: &ServerConfig,
    embedded: bool,
    embedded_host_id: &mut Option<u32>,
    active_server_mods: &[ModSyncEntry],
    protocol_version: u32,
    nickname: String,
    platform: String,
    client_version: String,
    connection_type: String,
    authenticated_count: &mut usize,
    authenticated_nicks: &mut HashSet<String>,
    out: &mut TickClientInputs,
) -> bool {
    let ver_label = sanitize_client_meta(&client_version, 48);
    let plat_label = sanitize_client_meta(&platform, 24);
    let conn_label = sanitize_client_meta(&connection_type, 24);
    let reject = |client: &mut ConnectedClient, out: &mut TickClientInputs, msg: String, log: &str| {
        crate::server_warn!(
            "[SERVER] Rejected login from {} (ID {}, nick='{}', version={}, platform={}, connection={}): {} ({})",
            client.addr,
            id,
            nickname,
            ver_label,
            plat_label,
            conn_label,
            log,
            msg
        );
        let _ = client.send_packet(&ServerPacket::LoginDisconnect { reason: msg });
        out.disconnected_clients.push((id, log.to_string()));
        false
    };
    if protocol_version != PROTOCOL_VERSION {
        return reject(
            client,
            out,
            format!("Protocol mismatch: server={}, client={}", PROTOCOL_VERSION, protocol_version),
            "Protocol version mismatch",
        );
    }
    if client.authenticated {
        return reject(client, out, "Handshake already completed".to_string(), "Repeated handshake");
    }
    if !is_valid_nickname(&nickname) {
        return reject(
            client,
            out,
            "Nickname must contain 1-24 letters, numbers, '_' or '-'".to_string(),
            "Invalid nickname",
        );
    }
    let nickname = nickname.trim().to_string();
    let relay_loopback = !embedded && config.relay_address.is_some() && client.addr.ip().is_loopback();
    let ip_str = client.addr.ip().to_string();
    if !relay_loopback {
        if let Some(reason) = core.bans.is_ip_banned(&ip_str) {
            let msg = if reason.is_empty() {
                "Your IP address is banned from this server.".to_string()
            } else {
                format!("Your IP address is banned: {reason}")
            };
            return reject(client, out, msg, "IP banned");
        }
    }
    if let Some(reason) = core.bans.is_banned(&nickname) {
        let msg = if reason.is_empty() {
            "You are banned from this server.".to_string()
        } else {
            format!("You are banned from this server: {reason}")
        };
        return reject(client, out, msg, "Player banned");
    }
    if !config
        .platform_filter_mode
        .is_allowed(&platform, &config.platform_filter_list)
    {
        let label = if platform.trim().is_empty() {
            "unknown"
        } else {
            platform.trim()
        };
        return reject(
            client,
            out,
            format!("Platform '{label}' is not allowed on this server."),
            "Platform disallowed",
        );
    }
    if authenticated_nicks.contains(&nickname.to_lowercase()) {
        return reject(client, out, "That nickname is already in use".to_string(), "Nickname already in use");
    }
    if *authenticated_count >= config.max_players {
        return reject(
            client,
            out,
            format!("Server is full! (max players: {})", config.max_players),
            "Server full",
        );
    }

    if !embedded && (config.op_password_required || config.enforce_passwords) {
        let rl_key = auth_rate_limit_key(client.addr.ip(), &nickname, relay_loopback);
        if is_auth_rate_limited(core, &rl_key) {
            return reject(
                client,
                out,
                "Too many failed authentication attempts. Please wait a minute and try again.".to_string(),
                "Auth rate limited",
            );
        }
        let is_op = core.ops.level_for(&nickname) >= PermissionLevel::Moderator;
        let has_stored_key = if config.enforce_passwords {
            core.ops.player_key_for(&nickname).is_some()
        } else {
            is_op && core.ops.op_key_for(&nickname).is_some()
        };
        // Avoid leaking OP status via `register` and block remote claiming of unbound OPs
        // when `enforce_passwords` is disabled.
        let register = config.enforce_passwords && !has_stored_key;
        let nonce = random_bytes_16();
        let server_id = core.ops.server_id();
        client.pending_op_auth = Some(PendingOpAuth {
            nickname,
            platform,
            client_version,
            connection_type,
            nonce,
            register,
            is_op,
        });
        let _ = client.send_packet(&ServerPacket::OpAuthChallenge {
            server_id,
            nonce,
            register,
        });
        return true;
    }

    complete_client_login(
        id,
        client,
        core,
        embedded,
        embedded_host_id,
        active_server_mods,
        nickname,
        platform,
        client_version,
        connection_type,
        None,
        authenticated_count,
        authenticated_nicks,
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_op_auth_response(
    id: u32,
    client: &mut ConnectedClient,
    core: &mut ServerCore,
    config: &ServerConfig,
    embedded: bool,
    embedded_host_id: &mut Option<u32>,
    active_server_mods: &[ModSyncEntry],
    has_password: bool,
    payload: [u8; 32],
    authenticated_count: &mut usize,
    authenticated_nicks: &mut HashSet<String>,
    out: &mut TickClientInputs,
) -> bool {
    let Some(pending) = client.pending_op_auth.take() else {
        if client.authenticated {
            return true;
        }
        let msg = "Unexpected OP authentication response before handshake.".to_string();
        let _ = client.send_packet(&ServerPacket::LoginDisconnect { reason: msg });
        out.disconnected_clients
            .push((id, "Unexpected OP auth response".to_string()));
        return false;
    };
    let ver_label = sanitize_client_meta(&pending.client_version, 48);
    let plat_label = sanitize_client_meta(&pending.platform, 24);
    let conn_label = sanitize_client_meta(&pending.connection_type, 24);
    let reject = |client: &mut ConnectedClient, out: &mut TickClientInputs, msg: String, log: &str| {
        crate::server_warn!(
            "[SERVER] Rejected OP auth from {} (ID {}, nick='{}', version={}, platform={}, connection={}): {} ({})",
            client.addr,
            id,
            pending.nickname,
            ver_label,
            plat_label,
            conn_label,
            log,
            msg
        );
        let _ = client.send_packet(&ServerPacket::LoginDisconnect { reason: msg });
        out.disconnected_clients.push((id, log.to_string()));
        false
    };
    if authenticated_nicks.contains(&pending.nickname.to_lowercase()) {
        return reject(
            client,
            out,
            "That nickname is already in use.".to_string(),
            "Nickname already in use",
        );
    }
    if *authenticated_count >= config.max_players {
        return reject(
            client,
            out,
            format!("Server is full! (max players: {})", config.max_players),
            "Server full",
        );
    }

    let relay_loopback = !embedded && config.relay_address.is_some() && client.addr.ip().is_loopback();
    let rl_key = auth_rate_limit_key(client.addr.ip(), &pending.nickname, relay_loopback);
    let must_have_password =
        config.enforce_passwords || (config.op_password_required && pending.is_op);
    let bound_key = if !pending.register && must_have_password {
        let stored_key = if config.enforce_passwords {
            core.ops.player_key_for(&pending.nickname)
        } else {
            core.ops.op_key_for(&pending.nickname)
        };
        let Some(stored_key) = stored_key else {
            return reject(
                client,
                out,
                "Operator key is not provisioned on the server. Provision the OP key via server configuration before logging in.".to_string(),
                "Operator key not provisioned",
            );
        };
        if !has_password {
            record_auth_failure(core, rl_key);
            return reject(
                client,
                out,
                "This account requires a Player Password. Enter your Player Password under your nickname in the Multiplayer menu and reconnect.".to_string(),
                "Missing player password",
            );
        }
        if !verify_op_proof(&pending.nonce, &stored_key, &payload) {
            record_auth_failure(core, rl_key);
            return reject(
                client,
                out,
                "Incorrect Player Password for this nickname. Check your Player Password under your nickname in the Multiplayer menu.".to_string(),
                "Invalid player password",
            );
        }
        core.auth_failures.remove(&rl_key);
        Some(stored_key)
    } else if pending.register && must_have_password {
        if !has_password {
            return reject(
                client,
                out,
                "This server requires a Player Password. Set a Player Password under your nickname in the Multiplayer menu and reconnect.".to_string(),
                "Player password required",
            );
        }
        core.ops.set_player_key(&pending.nickname, payload);
        core.auth_failures.remove(&rl_key);
        crate::server_info!(
            "[SERVER] Bound initial player password key for '{}'",
            pending.nickname
        );
        Some(payload)
    } else {
        has_password.then_some(payload)
    };

    complete_client_login(
        id,
        client,
        core,
        embedded,
        embedded_host_id,
        active_server_mods,
        pending.nickname,
        pending.platform,
        pending.client_version,
        pending.connection_type,
        bound_key,
        authenticated_count,
        authenticated_nicks,
    )
}

#[allow(clippy::too_many_arguments)]
fn complete_client_login(
    id: u32,
    client: &mut ConnectedClient,
    core: &mut ServerCore,
    embedded: bool,
    embedded_host_id: &mut Option<u32>,
    active_server_mods: &[ModSyncEntry],
    nickname: String,
    platform: String,
    client_version: String,
    connection_type: String,
    op_key: Option<[u8; 32]>,
    authenticated_count: &mut usize,
    authenticated_nicks: &mut HashSet<String>,
) -> bool {
    let version_label = sanitize_client_meta(&client_version, 48);
    let plat_label = sanitize_client_meta(&platform, 24);
    let conn_label = sanitize_client_meta(&connection_type, 24);
    client.nickname = nickname.clone();
    client.client_version = version_label.clone();
    client.platform = plat_label.clone();
    client.connection_type = conn_label.clone();
    client.authenticated = true;
    *authenticated_count += 1;
    authenticated_nicks.insert(nickname.to_lowercase());
    if embedded && embedded_host_id.is_none() {
        *embedded_host_id = Some(id);
    }
    let is_host = embedded && *embedded_host_id == Some(id);
    let saved_data = if is_host {
        None
    } else {
        load_player_data(std::path::Path::new("playerdata"), &nickname).unwrap_or_else(|err| {
            crate::server_error!(
                "[SERVER] Could not load player data for '{}' (ID {}): {}",
                nickname,
                id,
                err
            );
            None
        })
    };
    let sp = core.on_player_join(
        id,
        nickname.clone(),
        saved_data,
        is_host,
        client.addr.ip().is_loopback(),
        false,
        active_server_mods,
    );
    if let Some(player) = core.players.get_mut(&id) {
        player.op_key = op_key;
    }
    if !is_host {
        if let Some(saved_ach) =
            load_player_achievements(std::path::Path::new("playerdata"), &nickname)
        {
            core.set_player_achievement_progress(id, saved_ach);
        }
    }
    crate::server_info!(
        "{}",
        format_client_login_log(
            &nickname,
            id,
            client.addr,
            &version_label,
            &plat_label,
            &conn_label,
            sp.permission_level.to_u8(),
            sp.gamemode,
        )
    );
    true
}
