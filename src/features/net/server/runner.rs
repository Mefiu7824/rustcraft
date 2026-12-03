//! Główna pętla ticków serwera dedykowanego i wbudowanego (`run_dedicated_server`, `EmbeddedServer`, `EmbeddedServerState`).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, channel, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::discovery::LanDiscoveryHost;
use crate::features::net::protocol::*;
use crate::features::net::server_log::{init_server_logger_with_max_size, shutdown_server_logger};
use crate::features::player::RecipeBook;
use crate::features::server::{OpsStore, PermissionLevel, ServerCore, WorldPersistence};
use crate::features::world::DimensionId;

use super::client_io::read_client_packets;
use super::config::{
    bind_server_listener, persist_client_player_data, ConnectedClient, ServerConfig,
};
use super::dispatch::dispatch_core_outgoing;

#[derive(Clone)]
pub struct EmbeddedServerState {
    pub seed: u32,
    pub time_of_day: f32,
    pub spawn_pos: (f32, f32, f32),
    pub blocks: Vec<(i32, i32, i32, u8)>,
    pub mobs: Vec<MobSyncEntry>,
}

pub struct EmbeddedServer {
    pub port: u16,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl EmbeddedServer {
    pub fn start(preferred_port: u16, state: EmbeddedServerState) -> Result<Self, String> {
        let running = Arc::new(AtomicBool::new(true));
        let thread_running = Arc::clone(&running);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("rustcraft-embedded-server".to_string())
            .spawn(move || {
                run_server(
                    preferred_port,
                    state.seed,
                    Some(state),
                    true,
                    thread_running,
                    Some(ready_tx),
                );
            })
            .map_err(|e| format!("Could not start the multiplayer server: {e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(port)) => Ok(Self {
                port,
                running,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(error) => {
                running.store(false, Ordering::Release);
                let _ = thread.join();
                Err(format!("Multiplayer server did not start: {error}"))
            }
        }
    }
}

impl Drop for EmbeddedServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn run_dedicated_server(preferred_port: u16, seed: u32) {
    let running = Arc::new(AtomicBool::new(true));
    run_server(preferred_port, seed, None, false, running, None);
}

fn run_server(
    preferred_port: u16,
    seed: u32,
    embedded_state: Option<EmbeddedServerState>,
    embedded: bool,
    running: Arc<AtomicBool>,
    ready: Option<mpsc::SyncSender<Result<u16, String>>>,
) {
    let mut config = ServerConfig::load_or_create("server.properties");
    if preferred_port != DEFAULT_SERVER_PORT {
        config.server_port = preferred_port;
    }
    if seed != 0 {
        config.level_seed = seed;
    }
    if let Some(state) = embedded_state.as_ref() {
        config.level_seed = state.seed;
        config.spawn_pos = state.spawn_pos;
    } else {
        if config.level_seed == 0 {
            config.level_seed = crate::cli::generate_random_seed();
        }
        if config.spawn_pos == ServerConfig::default().spawn_pos {
            let safe = crate::features::world::World::find_spawn_position(config.level_seed);
            config.spawn_pos = (safe.x, safe.y, safe.z);
        }
    }

    if !embedded {
        let logs_dir =
            std::env::var("RUSTCRAFT_LOGS_DIR").unwrap_or_else(|_| config.logs_dir.clone());
        let max_log_size_bytes = config.max_log_size_mb * 1024 * 1024;
        let _ = init_server_logger_with_max_size(&logs_dir, max_log_size_bytes);
    }

    crate::server_info!("============================================================");
    crate::server_info!("           RustCraft Dedicated Multiplayer Server           ");
    crate::server_info!("============================================================");

    let (listener, port) = match bind_server_listener(config.server_port) {
        Ok(res) => res,
        Err(err) => {
            crate::server_error!("[SERVER] FATAL: {}", err);
            if let Some(ready) = ready {
                let _ = ready.send(Err(err));
                return;
            }
            std::process::exit(1);
        }
    };

    if let Some(ready) = ready {
        if ready.send(Ok(port)).is_err() {
            return;
        }
    }

    crate::server_info!("[SERVER] Successfully bound to 0.0.0.0:{}", port);
    crate::server_info!("[SERVER] World Seed: {}", config.level_seed);
    crate::server_info!("[SERVER] MOTD: \"{}\"", config.motd);
    crate::server_info!("[SERVER] Max Players: {}", config.max_players);
    crate::server_info!(
        "[SERVER] Default Spawn: ({:.1}, {:.1}, {:.1})",
        config.spawn_pos.0,
        config.spawn_pos.1,
        config.spawn_pos.2
    );
    crate::server_info!(
        "[SERVER] Gamemode: {}, PVP: {}, Difficulty: {}",
        config.gamemode,
        config.pvp,
        config.difficulty
    );
    crate::server_info!("[SERVER] Type 'help' for a list of terminal console commands.");
    crate::server_info!("------------------------------------------------------------");

    let (cmd_tx, cmd_rx): (mpsc::Sender<String>, Receiver<String>) = channel();
    if !embedded {
        let r_clone = Arc::clone(&running);
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            while r_clone.load(Ordering::Relaxed) {
                line.clear();
                if stdin.read_line(&mut line).is_ok() {
                    let trimmed = line.trim().to_string();
                    if !trimmed.is_empty() {
                        let _ = cmd_tx.send(trimmed);
                    }
                } else {
                    break;
                }
            }
        });
    } else {
        drop(cmd_tx);
    }

    let mut clients: HashMap<u32, ConnectedClient> = HashMap::new();
    let mut next_client_id: u32 = 1;
    let mut embedded_host_id = None;
    let core_config = config.to_core_config();
    let ops_store = if !embedded {
        OpsStore::load_file("ops.txt", core_config.op_permission_level)
    } else {
        OpsStore::memory(PermissionLevel::Owner)
    };
    let persistence = if embedded {
        WorldPersistence::Memory
    } else {
        WorldPersistence::Directory(std::path::PathBuf::from(&config.level_name))
    };
    let mut core = ServerCore::new(core_config, ops_store, persistence);
    if let Some(state) = embedded_state.as_ref() {
        core.time_of_day = state.time_of_day;
        for &(x, y, z, b) in &state.blocks {
            core.world
                .ensure_chunk_sync(DimensionId::Overworld, x >> 4, z >> 4);
            core.world.set_block(
                DimensionId::Overworld,
                IVec3::new(x, y, z),
                BlockId::from_u8(b),
            );
        }
        core.modified_block_count = state.blocks.len();
        core.entities.hydrate_initial_mobs(&state.mobs);
    }
    core.world.pregenerate_spawn(core.config.spawn_pos, 2);
    let mut time_of_day;
    let spawn_pos = core.config.spawn_pos;

    let mut recipe_book = RecipeBook::new();
    crate::engine::modding::ModManager::load_mods(&mut recipe_book);
    let active_server_mods = crate::engine::modding::ModManager::get_active_mod_files();
    if !active_server_mods.is_empty() {
        crate::server_info!(
            "[SERVER] Active mod(s) enabled for auto-download (Source engine style):"
        );
        for m in &active_server_mods {
            crate::server_info!("         - {}", m.mod_id);
        }
    }

    let start_time = Instant::now();
    let tick_duration = Duration::from_millis(50);
    let mut tick_counter: u64 = 0;

    let mut lan_discovery = LanDiscoveryHost::new(port, &config.motd, config.max_players as u32);

    if !embedded {
        if let (Some(relay_addr), Some(relay_code)) =
            (config.relay_address.clone(), config.relay_code.clone())
        {
            let bridge_running = Arc::clone(&running);
            let local_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let _ = thread::Builder::new()
                .name("rustcraft-server-relay-bridge".to_string())
                .spawn(move || {
                    while bridge_running.load(Ordering::Acquire) {
                        match crate::features::net::relay::ReverseTunnelHost::connect(
                            &relay_addr,
                            relay_code.clone(),
                            local_addr,
                        ) {
                            Ok(tunnel) => {
                                crate::server_info!(
                                    "[SERVER] Relay bridge connected to {} (browser/WASM players enabled)",
                                    relay_addr
                                );
                                while bridge_running.load(Ordering::Acquire) && !tunnel.is_finished()
                                {
                                    thread::sleep(Duration::from_millis(500));
                                }
                                if bridge_running.load(Ordering::Acquire) {
                                    crate::server_info!(
                                        "[SERVER] Relay bridge to {} disconnected; reconnecting...",
                                        relay_addr
                                    );
                                }
                            }
                            Err(err) => {
                                crate::server_info!(
                                    "[SERVER] Relay bridge to {} failed ({}); retrying in 5s...",
                                    relay_addr,
                                    err
                                );
                            }
                        }
                        for _ in 0..10 {
                            if !bridge_running.load(Ordering::Acquire) {
                                break;
                            }
                            thread::sleep(Duration::from_millis(500));
                        }
                    }
                });
        }
    }

    let mut last_fps_check = Instant::now();
    let mut ticks_in_second = 0;
    let mut current_tps = 20.0;
    let mut tick_work_ms_total = 0.0;
    let mut current_mspt = 0.0;

    while running.load(Ordering::Relaxed) {
        let frame_start = Instant::now();

        while let Ok((stream, addr)) = listener.accept() {
            if per_ip_connection_limit_reached(
                clients.values().map(|client| client.addr.ip()),
                addr.ip(),
            ) {
                crate::log_warn!(
                    "SERVER",
                    "Rejected connection from {addr}: per-IP connection limit reached"
                );
                continue;
            }

            if let Err(error) = stream.set_nonblocking(true) {
                crate::log_warn!(
                    "SERVER",
                    "Could not configure client socket {addr}: {error}"
                );
                continue;
            }
            let _ = stream.set_nodelay(true);
            let id = next_client_id;
            next_client_id += 1;
            crate::server_info!(
                "[SERVER] Incoming connection from {} (Assigned Player ID: {})",
                addr,
                id
            );
            let accepted_at = Instant::now();
            clients.insert(
                id,
                ConnectedClient {
                    id,
                    stream,
                    tx_buffer: Vec::new(),
                    tx_offset: 0,
                    output_failed: false,
                    addr,
                    accepted_at,
                    nickname: format!("Player{}", id),
                    authenticated: false,
                    op_authenticated: false,
                    player_data: None,
                    ping_ms: 0,
                    x: spawn_pos.0,
                    y: spawn_pos.1,
                    z: spawn_pos.2,
                    yaw: 0.0,
                    pitch: 0.0,
                    is_sneaking: false,
                    is_sprinting: false,
                    dimension: 0,
                    last_move_at: accepted_at,
                    horizontal_move_budget: 1.0,
                    vertical_move_budget: 1.0,
                    last_safe_pos: spawn_pos,
                    airborne_since: None,
                    airborne_start_y: spawn_pos.1,
                    packet_window_started: accepted_at,
                    packets_in_window: 0,
                    last_chat_at: None,
                    rx_buffer: Vec::with_capacity(1024),
                    last_ping_sent: Instant::now(),
                    pending_ping_seq: None,
                    next_ping_seq: 0,
                },
            );
        }

        let cur_time = core.time_of_day;
        let mut inputs = read_client_packets(
            &mut clients,
            &mut core,
            &config,
            embedded,
            &mut embedded_host_id,
            &active_server_mods,
            spawn_pos,
            cur_time,
        );

        for (attacker_id, target_id) in inputs.pending_attacks {
            let attacker_name = core
                .players
                .get(&attacker_id)
                .map(|player| player.nickname.clone());
            let target_name = core
                .players
                .get(&target_id)
                .map(|player| player.nickname.clone());
            if core.handle_attack_player(attacker_id, target_id) {
                if let (Some(attacker_name), Some(target_name)) = (attacker_name, target_name) {
                    crate::server_info!(
                        "[SERVER PVP] Player '{}' (ID {}) hit '{}' (ID {})",
                        attacker_name,
                        attacker_id,
                        target_name,
                        target_id
                    );
                }
            }
        }

        core.tps = current_tps;
        core.mspt = current_mspt;
        core.uptime_secs = start_time.elapsed().as_secs();

        for (sender_id, cmd_text) in inputs.in_game_commands {
            core.execute_command(Some(sender_id), &cmd_text);
        }

        for (id, reason) in inputs.disconnected_clients {
            disconnect_client(
                id,
                reason,
                &mut clients,
                &mut core,
                embedded,
                embedded_host_id,
                &running,
                &mut inputs.broadcast_packets,
            );
        }

        while let Ok(cmd_line) = cmd_rx.try_recv() {
            core.execute_command(None, &cmd_line);
        }
        core.tick(0.05);
        time_of_day = core.time_of_day;
        dispatch_core_outgoing(
            &mut core,
            &mut clients,
            &mut inputs.broadcast_packets,
            &mut time_of_day,
            &running,
        );

        for packet in &inputs.broadcast_packets {
            for client in clients.values_mut() {
                let _ = client.send_packet(packet);
            }
        }

        if !inputs.player_pos_updates.is_empty() && clients.len() > 1 {
            let pos_packet = ServerPacket::PlayerPositions {
                updates: inputs.player_pos_updates,
            };
            for client in clients.values_mut() {
                let _ = client.send_packet(&pos_packet);
            }
        }

        for client in clients.values_mut() {
            if client.pending_ping_seq.is_some()
                && client.last_ping_sent.elapsed() >= Duration::from_secs(3)
            {
                client.pending_ping_seq = None;
            }
            if client.authenticated
                && client.pending_ping_seq.is_none()
                && client.last_ping_sent.elapsed() >= Duration::from_secs(1)
            {
                let seq = client.next_ping_seq;
                client.next_ping_seq = client.next_ping_seq.wrapping_add(1);
                client.pending_ping_seq = Some(seq);
                client.last_ping_sent = Instant::now();
                if !client.send_packet(&ServerPacket::Ping { seq }) {
                    crate::log_warn!("SERVER", "Failed to send ping to '{}'", client.nickname);
                }
            }
        }

        tick_counter += 1;
        if tick_counter % 20 == 0 {
            let player_list: Vec<PlayerInfo> = clients
                .values()
                .filter(|client| client.authenticated)
                .map(|c| PlayerInfo {
                    id: c.id,
                    nickname: c.nickname.clone(),
                    ping_ms: c.ping_ms,
                })
                .collect();
            let list_packet = ServerPacket::PlayerList {
                players: player_list,
            };

            for client in clients.values_mut().filter(|client| client.authenticated) {
                let _ = client.send_packet(&list_packet);
            }
        }

        let failed_flush_ids: Vec<u32> = clients
            .iter_mut()
            .filter_map(|(&id, client)| (!client.flush_outgoing()).then_some(id))
            .collect();
        if !failed_flush_ids.is_empty() {
            let mut late_broadcasts = Vec::new();
            for id in failed_flush_ids {
                disconnect_client(
                    id,
                    "Network write failed".to_string(),
                    &mut clients,
                    &mut core,
                    embedded,
                    embedded_host_id,
                    &running,
                    &mut late_broadcasts,
                );
            }
            for packet in &late_broadcasts {
                for client in clients.values_mut() {
                    if client.send_packet(packet) {
                        let _ = client.flush_outgoing();
                    }
                }
            }
        }

        lan_discovery.update(
            clients
                .values()
                .filter(|client| client.authenticated)
                .count() as u32,
        );

        ticks_in_second += 1;
        tick_work_ms_total += frame_start.elapsed().as_secs_f32() * 1000.0;
        if last_fps_check.elapsed() >= Duration::from_secs(1) {
            let sample_seconds = last_fps_check.elapsed().as_secs_f32();
            current_tps = ticks_in_second as f32 / sample_seconds;
            current_mspt = tick_work_ms_total / ticks_in_second.max(1) as f32;
            ticks_in_second = 0;
            tick_work_ms_total = 0.0;
            last_fps_check = Instant::now();
        }

        let elapsed = frame_start.elapsed();
        if elapsed < tick_duration {
            std::thread::sleep(tick_duration - elapsed);
        }
    }

    crate::server_info!("[SERVER] Server shutting down... Disconnecting all active players.");
    let _ = core.save_world();
    for client in clients.values_mut() {
        if client.authenticated {
            if let Some(ref mut data) = client.player_data {
                core.write_server_inventory_into_player_data(client.id, data);
            }
            persist_client_player_data(client);
        }
        let _ = client.send_packet(&ServerPacket::LoginDisconnect {
            reason: "Server shut down by host console".to_string(),
        });
        let _ = client.flush_outgoing();
    }
    crate::server_info!("[SERVER] Goodbye!");
    if !embedded {
        shutdown_server_logger();
    }
}

#[allow(clippy::too_many_arguments)]
fn disconnect_client(
    id: u32,
    reason: String,
    clients: &mut HashMap<u32, ConnectedClient>,
    core: &mut ServerCore,
    embedded: bool,
    embedded_host_id: Option<u32>,
    running: &AtomicBool,
    broadcast_packets: &mut Vec<ServerPacket>,
) {
    if let Some(client) = clients.get_mut(&id) {
        if client.authenticated {
            if let Some(ref mut data) = client.player_data {
                core.write_server_inventory_into_player_data(id, data);
            }
        }
    }
    core.remove_player(id);
    if let Some(mut client) = clients.remove(&id) {
        let _ = client.flush_outgoing();
        let was_authenticated = client.authenticated;
        if was_authenticated {
            persist_client_player_data(&mut client);
        }
        if embedded && embedded_host_id == Some(id) {
            running.store(false, Ordering::Release);
        }
        crate::server_info!(
            "[SERVER] Player '{}' (ID {}) disconnected: {}",
            client.nickname,
            id,
            reason
        );
        if was_authenticated {
            broadcast_packets.push(ServerPacket::PlayerLeft {
                id,
                nickname: client.nickname.clone(),
                reason,
            });
            broadcast_packets.push(ServerPacket::ChatMessage {
                sender: "Server".to_string(),
                text: format!("{} left the game", client.nickname),
                is_system: true,
            });
        }
    }
}

const MAX_CONNECTIONS_PER_IP: usize = 5;

fn per_ip_connection_limit_reached(
    active_ips: impl Iterator<Item = IpAddr>,
    incoming_ip: IpAddr,
) -> bool {
    active_ips
        .filter(|&active_ip| active_ip == incoming_ip)
        .count()
        >= MAX_CONNECTIONS_PER_IP
}

#[cfg(test)]
mod tests {
    use super::per_ip_connection_limit_reached;
    use std::net::{IpAddr, Ipv4Addr};

    #[test]
    fn per_ip_connection_limit_rejects_the_sixth_connection() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(!per_ip_connection_limit_reached([ip; 4].into_iter(), ip));
        assert!(!per_ip_connection_limit_reached(
            [
                ip,
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                ip,
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                ip,
            ]
            .into_iter(),
            ip
        ));
        assert!(per_ip_connection_limit_reached([ip; 5].into_iter(), ip));
        assert!(!per_ip_connection_limit_reached(
            [
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            ]
            .into_iter(),
            ip
        ));
    }
}
