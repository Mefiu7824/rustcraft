use std::thread;
use std::time::{Duration, Instant};

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::client::{NetworkClient, NetworkEvent};
use crate::features::net::protocol::MobSyncEntry;

use super::runner::{EmbeddedServer, EmbeddedServerState};

#[test]
fn embedded_server_hydrates_initial_state_and_syncs_late_joiners() {
    let initial_mob = MobSyncEntry {
        id: 7,
        kind: MobKind::Zombie as u8,
        x: 4.0,
        y: 65.0,
        z: -2.0,
        yaw: 0.5,
        health: 20.0,
        is_dead: false,
        walk_phase: 1.0,
        is_baby: false,
        wool_color: 0,
        is_sheared: false,
        is_puffed: false,
        fuse: 0.0,
        is_ignited: false,
        dimension: 0,
        custom_name: None,
        flags: 0,
        skin_hash: None,
    };
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 98765,
            time_of_day: 42.0,
            spawn_pos: (3.5, 65.0, -2.5),
            blocks: vec![(3, 10, -2, BlockId::Stone.to_u8())],
            mobs: vec![initial_mob.clone()],
            ..Default::default()
        },
    )
    .unwrap();
    let mut client = NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "Host").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut connected_time = None;
    let mut host_received_mob_snapshot = false;
    let mut host_received_weather = false;
    let mut spawn_chunk_has_stone = false;
    while Instant::now() < deadline
        && (connected_time.is_none()
            || !host_received_mob_snapshot
            || !host_received_weather
            || !spawn_chunk_has_stone)
    {
        for event in client.update(0.05) {
            match event {
                NetworkEvent::Connected { time_of_day, .. } => connected_time = Some(time_of_day),
                NetworkEvent::MobSnapshot { mobs } => {
                    host_received_mob_snapshot |= mobs.iter().any(|m| m.id == initial_mob.id);
                }
                NetworkEvent::WeatherSync { .. } => {
                    host_received_weather = true;
                }
                NetworkEvent::ChunkData {
                    dimension: 0,
                    cx: 0,
                    cz: -1,
                    compressed,
                } => {
                    let (blocks, _, _) = crate::features::world::decode_chunk_payload(&compressed).unwrap();
                    let chunk = crate::features::world::Chunk::new(0, -1, blocks, false);
                    spawn_chunk_has_stone = chunk.get_local(3, 10, 14) == BlockId::Stone;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(connected_time.expect("host client should log in") >= 42.0);
    assert!(spawn_chunk_has_stone, "streamed chunk should include initial stone block");
    assert!(host_received_mob_snapshot, "host should receive server-hydrated mobs");
    assert!(host_received_weather, "host should receive server weather state");

    let host_position = Vec3::new(31.0, 58.0, -8.0);
    client.send_chat("/gamemode creative");
    thread::sleep(Duration::from_millis(800));
    client.send_chat("/tp 31 58 -8");
    thread::sleep(Duration::from_millis(100));
    client.update(0.05);
    client.send_position(host_position, 0.3, -0.1, false, true, false, 0);
    let mut observer =
        NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "Observer").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut observer_received_mobs = false;
    let mut observer_has_target_chunk = false;
    while Instant::now() < deadline && !(observer_received_mobs && observer_has_target_chunk) {
        client.update(0.05);
        for event in observer.update(0.05) {
            match event {
                NetworkEvent::MobSnapshot { mobs } => {
                    observer_received_mobs |= mobs.iter().any(|m| m.id == initial_mob.id);
                }
                NetworkEvent::ChunkData {
                    dimension: 0,
                    cx: 1,
                    cz: -1,
                    ..
                } => {
                    observer_has_target_chunk = true;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(observer_received_mobs);
    assert!(observer_has_target_chunk);
    let host_id = client.local_id.expect("host should have an assigned ID");
    let replicated_host = observer
        .remote_players
        .get(&host_id)
        .expect("late joiner should receive existing players");
    assert_eq!(replicated_host.target_pos, host_position);
    assert_eq!(replicated_host.target_yaw, 0.3);

    let changed_block = (30, 58, -8, BlockId::Dirt.to_u8());
    client.send_block_change(
        changed_block.0,
        changed_block.1,
        changed_block.2,
        changed_block.3,
        0,
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut observer_received_block = false;
    while Instant::now() < deadline && !observer_received_block {
        client.update(0.05);
        for event in observer.update(0.05) {
            if let NetworkEvent::BlockChanged { x, y, z, block, .. } = event {
                observer_received_block = (x, y, z, block) == changed_block;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(observer_received_block);

    let mut late_joiner =
        NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "LateJoiner").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut late_joiner_has_dirt = false;
    while Instant::now() < deadline && !late_joiner_has_dirt {
        client.update(0.05);
        observer.update(0.05);
        for event in late_joiner.update(0.05) {
            if let NetworkEvent::ChunkData {
                dimension: 0,
                cx: 1,
                cz: -1,
                compressed,
            } = event
            {
                let (blocks, _, _) = crate::features::world::decode_chunk_payload(&compressed).unwrap();
                let chunk = crate::features::world::Chunk::new(1, -1, blocks, false);
                late_joiner_has_dirt = chunk.get_local(14, 58, 8) == BlockId::Dirt;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        late_joiner_has_dirt,
        "late joiner should receive modified block inside streamed chunk"
    );

    late_joiner.disconnect();
    observer.disconnect();
    client.disconnect();
    drop(server);
}

fn io_test_core() -> crate::features::server::ServerCore {
    use crate::features::server::{OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, WorldPersistence};
    ServerCore::new(
        ServerCoreConfig {
            level_seed: 133742, motd: String::new(), max_players: 8, pvp: true,
            default_gamemode: 0, force_gamemode: false,
            op_permission_level: PermissionLevel::Owner, allow_spawn_command: false,
            difficulty: "normal".to_string(), view_distance: 4,
            spawn_pos: (8.5, 60.0, 8.5), level_name: "test".to_string(),
            spawn_protection_pvp: true,
            auto_save_interval_secs: 60, skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            ..ServerCoreConfig::default()
        },
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn io_test_client_pair(id: u32) -> (super::config::ConnectedClient, std::net::TcpStream) {
    use std::net::{TcpListener, TcpStream};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let sender = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, addr) = listener.accept().unwrap();
    stream.set_nonblocking(true).unwrap();
    let now = Instant::now();
    let client = super::config::ConnectedClient {
        id, stream, tx_buffer: Vec::new(), tx_offset: 0, output_failed: false,
        addr, accepted_at: now, nickname: "Test".to_string(),
        client_version: String::new(), platform: String::new(), connection_type: String::new(),
        authenticated: true,
        pending_op_auth: None,
        ping_ms: 0, packet_window_started: now, packets_in_window: 0,
        last_chat_at: None, rx_buffer: Vec::new(), last_ping_sent: now,
        pending_ping_seq: None, next_ping_seq: 0,
    };
    (client, sender)
}

#[test]
fn packet_rate_limit_allows_default_packets_and_rejects_the_next() {
    let (mut client, _s) = io_test_client_pair(1);
    let limit = super::config::ServerConfig::default().anticheat.max_packets_per_second;
    for _ in 0..limit {
        assert!(client.record_packet_with_limit(limit));
    }
    assert!(!client.record_packet_with_limit(limit));
}

#[test]
fn unauthenticated_handshake_times_out_after_five_seconds() {
    use std::collections::HashMap;
    let mut core = io_test_core();
    let (mut client, _s) = io_test_client_pair(1);
    client.authenticated = false;
    client.accepted_at = Instant::now() - Duration::from_secs(6);
    let mut clients = HashMap::from([(1, client)]);
    let mut host = None;
    let inputs = super::client_io::read_client_packets(
        &mut clients, &mut core, &super::config::ServerConfig::default(), false, &mut host, &[],
    );
    assert_eq!(inputs.disconnected_clients, vec![(1, "Handshake timeout".to_string())]);
}

#[test]
fn chat_rejects_oversized_and_control_character_messages() {
    use crate::features::net::protocol::{ClientPacket, ServerPacket};
    use crate::features::server::ServerOutgoing;
    use std::collections::HashMap;
    use std::io::Write;
    let mut core = io_test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    let (client, mut sender) = io_test_client_pair(1);
    let mut clients = HashMap::from([(1, client)]);
    let mut host = None;
    for text in ["x".repeat(257), "bad\nmessage".to_string(), "/help".to_string()] {
        sender.write_all(&ClientPacket::ChatMessage { text }.serialize()).unwrap();
    }
    let inputs = super::client_io::read_client_packets(
        &mut clients, &mut core, &super::config::ServerConfig::default(), false, &mut host, &[],
    );
    assert!(inputs.broadcast_packets.is_empty());
    assert!(core.drain_outgoing().iter().any(|e| matches!(
        e, ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, .. }) if text.contains("Commands")
    )));
}

#[test]
fn client_combat_and_death_packets_cannot_override_server_authority() {
    use crate::features::net::protocol::ClientPacket;
    use std::collections::HashMap;
    use std::io::Write;
    let mut core = io_test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    core.add_player(2, "Bob".to_string(), Some(0), false, (10.5, 60.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(crate::features::player::ItemStack::new(BlockId::WoodenSword, 1));
    let (client, mut sender) = io_test_client_pair(1);
    let mut clients = HashMap::from([(1, client)]);
    let mut host = None;
    sender.write_all(&ClientPacket::AttackPlayer { target_id: 2, damage: 9999.0 }.serialize()).unwrap();
    let _ = super::client_io::read_client_packets(
        &mut clients, &mut core, &super::config::ServerConfig::default(), false, &mut host, &[],
    );
    assert_eq!(core.players[&2].health, 14.0);
    assert!(!core.is_player_dead(2));
    sender.write_all(&ClientPacket::PlayerDeath { cause: crate::features::player::DeathCause::Unknown }.serialize()).unwrap();
    let _ = super::client_io::read_client_packets(
        &mut clients, &mut core, &super::config::ServerConfig::default(), false, &mut host, &[],
    );
    assert!(!core.is_player_dead(1));
    assert_eq!(core.players[&1].health, 20.0);
}

#[test]
fn op_password_challenge_response_authenticates_rejects_wrong_and_resets_on_deop() {
    use crate::features::net::protocol::{extract_packets, ClientPacket, ServerPacket, PROTOCOL_VERSION};
    use crate::features::server::op_auth::{compute_op_proof, derive_op_key};
    use crate::features::server::PermissionLevel;
    use std::collections::HashMap;
    use std::io::Write;

    let mut core = io_test_core();
    core.config.op_password_required = true;
    let mut config = super::config::ServerConfig::default();
    config.op_password_required = true;
    core.ops.set_level("Admin", PermissionLevel::Owner);
    let server_id = core.ops.server_id();
    let stored_key = derive_op_key(&server_id, "Admin", "correcthorse");
    core.ops.set_op_key("Admin", stored_key);

    // 1) Wrong password is rejected with a clear message
    let (mut client_bad, mut sender_bad) = io_test_client_pair(1);
    client_bad.authenticated = false;
    let mut clients = HashMap::from([(1, client_bad)]);
    let mut host = None;
    sender_bad
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "Admin".to_string(),
                platform: "linux".to_string(),
                client_version: "abc1234".to_string(),
                connection_type: "tcp".to_string(),
            }
            .serialize(),
        )
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut challenge_buf = clients.get(&1).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut challenge_buf).unwrap();
    let (chal_sid, chal_nonce, chal_reg) = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { server_id, nonce, register } => (server_id, nonce, register),
        other => panic!("expected OpAuthChallenge, got {other:?}"),
    };
    assert_eq!(chal_sid, server_id);
    assert!(!chal_reg);

    let wrong_key = derive_op_key(&chal_sid, "Admin", "wrongpass");
    let wrong_proof = compute_op_proof(&chal_nonce, &wrong_key);
    sender_bad
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: wrong_proof }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert_eq!(inputs.disconnected_clients, vec![(1, "Invalid player password".to_string())]);
    assert!(!clients[&1].authenticated);

    // 2) Correct password authenticates via one-time proof
    let (mut client_ok, mut sender_ok) = io_test_client_pair(2);
    client_ok.authenticated = false;
    let mut clients = HashMap::from([(2, client_ok)]);
    sender_ok
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "Admin".to_string(),
                platform: "linux".to_string(),
                client_version: "abc1234".to_string(),
                connection_type: "tcp-relay".to_string(),
            }
            .serialize(),
        )
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut challenge_buf = clients.get(&2).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut challenge_buf).unwrap();
    let nonce = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { nonce, register: false, .. } => nonce,
        other => panic!("expected OpAuthChallenge, got {other:?}"),
    };
    let good_proof = compute_op_proof(&nonce, &stored_key);
    sender_ok
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: good_proof }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&2].authenticated);
    assert_eq!(core.players[&2].permission_level, PermissionLevel::Owner);

    // 3) /deop clears stored op_key so re-opping resets password
    core.execute_command(None, "/deop Admin");
    assert_eq!(core.ops.level_for("Admin"), PermissionLevel::Player);
    assert!(core.ops.op_key_for("Admin").is_none());
}

#[test]
fn op_password_required_kicks_unbound_op_without_password_and_binds_on_first_login() {
    use crate::features::net::protocol::{extract_packets, ClientPacket, ServerPacket, PROTOCOL_VERSION};
    use crate::features::server::op_auth::derive_op_key;
    use crate::features::server::PermissionLevel;
    use std::collections::HashMap;
    use std::io::Write;

    let mut core = io_test_core();
    core.config.op_password_required = true;
    let mut config = super::config::ServerConfig::default();
    config.op_password_required = true;
    core.ops.set_level("NewOp", PermissionLevel::Admin);
    assert!(core.ops.op_key_for("NewOp").is_none());

    // Without password -> kicked with clear instruction
    let (mut client_empty, mut sender_empty) = io_test_client_pair(1);
    client_empty.authenticated = false;
    let mut clients = HashMap::from([(1, client_empty)]);
    let mut host = None;
    sender_empty
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "NewOp".to_string(),
                platform: "linux".to_string(),
                client_version: "abc1234".to_string(),
                connection_type: "tcp".to_string(),
            }
            .serialize(),
        )
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    sender_empty
        .write_all(&ClientPacket::OpAuthResponse { has_password: false, payload: [0u8; 32] }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert_eq!(inputs.disconnected_clients, vec![(1, "Player password required".to_string())]);

    // With password -> registers op_key and completes login
    let (mut client_reg, mut sender_reg) = io_test_client_pair(2);
    client_reg.authenticated = false;
    let mut clients = HashMap::from([(2, client_reg)]);
    sender_reg
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "NewOp".to_string(),
                platform: "linux".to_string(),
                client_version: "abc1234".to_string(),
                connection_type: "tcp".to_string(),
            }
            .serialize(),
        )
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut challenge_buf = clients.get(&2).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut challenge_buf).unwrap();
    let server_id = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { server_id, register: true, .. } => server_id,
        other => panic!("expected register OpAuthChallenge, got {other:?}"),
    };
    let key = derive_op_key(&server_id, "NewOp", "firstpass");
    sender_reg
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: key }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&2].authenticated);
    assert_eq!(core.ops.op_key_for("NewOp"), Some(key));
}

#[test]
fn read_loop_drains_multiple_coalesced_packets_in_one_tick() {
    use crate::features::net::protocol::{extract_packets, ClientPacket, InventorySnapshot, PlayerItemStack, ServerPacket};
    use std::collections::HashMap;
    use std::io::Write;
    let mut core = io_test_core();
    core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
    let (mut client, mut sender) = io_test_client_pair(1);
    client.nickname = "Alice".to_string();
    let sample_inv = InventorySnapshot {
        selected_hotbar_slot: 0,
        hotbar: std::array::from_fn(|_| Some(PlayerItemStack { block: 1, count: 1, durability: 0, meta_id: 0 })),
        main: std::array::from_fn(|_| Some(PlayerItemStack { block: 2, count: 1, durability: 0, meta_id: 0 })),
        armor: std::array::from_fn(|_| None), offhand: None, cursor: None,
    };
    let mut wire = Vec::new();
    for _ in 0..80 {
        wire.extend_from_slice(&ClientPacket::InventoryRearrange { base_rev: 0, inv: sample_inv.clone() }.serialize());
    }
    for step in [8.51_f32, 8.52, 8.53] {
        wire.extend_from_slice(&ClientPacket::PlayerMove {
            x: step, y: 60.0, z: 8.5, yaw: 0.0, pitch: 0.0,
            is_sneaking: false, is_sprinting: false, is_blocking: false, dimension: 0, last_teleport_id: 0,
        }.serialize());
    }
    wire.extend_from_slice(&ClientPacket::Ping { seq: 999 }.serialize());
    assert!(wire.len() > 8192);
    sender.write_all(&wire).unwrap();
    let mut clients = HashMap::from([(1, client)]);
    let mut host = None;
    let _ = super::client_io::read_client_packets(
        &mut clients, &mut core, &super::config::ServerConfig::default(), false, &mut host, &[],
    );
    let client = clients.get_mut(&1).unwrap();
    assert!(client.rx_buffer.is_empty());
    let pos_updates = core.take_pending_pos_updates();
    assert_eq!(pos_updates.len(), 1);
    assert!((pos_updates[0].x - 8.53).abs() < 1e-4);
    let outgoing = extract_packets(&mut client.tx_buffer).unwrap();
    assert!(outgoing.iter().any(|raw| matches!(ServerPacket::deserialize(raw), Ok(ServerPacket::Pong { seq: 999 }))));
}

#[test]
fn enforce_passwords_binds_on_first_join_and_rejects_impersonators() {
    use crate::features::net::protocol::{extract_packets, ClientPacket, ServerPacket, PROTOCOL_VERSION};
    use crate::features::server::op_auth::{compute_op_proof, derive_op_key};
    use std::collections::HashMap;
    use std::io::Write;

    let mut core = io_test_core();
    core.config.op_password_required = true;
    core.config.enforce_passwords = true;
    let mut config = super::config::ServerConfig::default();
    config.op_password_required = true;
    config.enforce_passwords = true;

    // 1) Non-OP joining without password is rejected when enforce_passwords=true
    let (mut c_empty, mut s_empty) = io_test_client_pair(1);
    c_empty.authenticated = false;
    let mut clients = HashMap::from([(1, c_empty)]);
    let mut host = None;
    s_empty
        .write_all(&ClientPacket::Handshake { protocol_version: PROTOCOL_VERSION, nickname: "Bob".into(), platform: "linux".into(), client_version: "abc1234".into(), connection_type: "tcp".into() }.serialize())
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    s_empty
        .write_all(&ClientPacket::OpAuthResponse { has_password: false, payload: [0u8; 32] }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert_eq!(inputs.disconnected_clients, vec![(1, "Player password required".to_string())]);

    // 2) First join with password binds "Bob" to that key
    let (mut c_bind, mut s_bind) = io_test_client_pair(2);
    c_bind.authenticated = false;
    let mut clients = HashMap::from([(2, c_bind)]);
    s_bind
        .write_all(&ClientPacket::Handshake { protocol_version: PROTOCOL_VERSION, nickname: "Bob".into(), platform: "linux".into(), client_version: "abc1234".into(), connection_type: "tcp".into() }.serialize())
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut buf = clients.get(&2).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut buf).unwrap();
    let server_id = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { server_id, register: true, .. } => server_id,
        other => panic!("expected register challenge, got {other:?}"),
    };
    let bob_key = derive_op_key(&server_id, "Bob", "bobsecret");
    s_bind
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: bob_key }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&2].authenticated);
    assert_eq!(core.ops.player_key_for("Bob"), Some(bob_key));
    core.remove_player(2);

    // 3) Impersonator joining as "Bob" with wrong password is rejected
    let (mut c_bad, mut s_bad) = io_test_client_pair(3);
    c_bad.authenticated = false;
    let mut clients = HashMap::from([(3, c_bad)]);
    s_bad
        .write_all(&ClientPacket::Handshake { protocol_version: PROTOCOL_VERSION, nickname: "Bob".into(), platform: "linux".into(), client_version: "abc1234".into(), connection_type: "tcp".into() }.serialize())
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut buf = clients.get(&3).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut buf).unwrap();
    let nonce = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { nonce, register: false, .. } => nonce,
        other => panic!("expected verify challenge, got {other:?}"),
    };
    let bad_proof = compute_op_proof(&nonce, &derive_op_key(&server_id, "Bob", "wrong"));
    s_bad
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: bad_proof }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert_eq!(inputs.disconnected_clients, vec![(3, "Invalid player password".to_string())]);

    // 4) Real Bob rejoining with matching password succeeds
    let (mut c_ok, mut s_ok) = io_test_client_pair(4);
    c_ok.authenticated = false;
    let mut clients = HashMap::from([(4, c_ok)]);
    s_ok
        .write_all(&ClientPacket::Handshake { protocol_version: PROTOCOL_VERSION, nickname: "Bob".into(), platform: "linux".into(), client_version: "abc1234".into(), connection_type: "tcp".into() }.serialize())
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    let mut buf = clients.get(&4).unwrap().tx_buffer.clone();
    let pkts = extract_packets(&mut buf).unwrap();
    let nonce = match ServerPacket::deserialize(&pkts[0]).unwrap() {
        ServerPacket::OpAuthChallenge { nonce, register: false, .. } => nonce,
        other => panic!("expected verify challenge, got {other:?}"),
    };
    let good_proof = compute_op_proof(&nonce, &bob_key);
    s_ok
        .write_all(&ClientPacket::OpAuthResponse { has_password: true, payload: good_proof }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&4].authenticated);
}

#[test]
fn enforce_passwords_false_allows_non_op_without_password() {
    use crate::features::net::protocol::{ClientPacket, PROTOCOL_VERSION};
    use std::collections::HashMap;
    use std::io::Write;

    let mut core = io_test_core();
    core.config.op_password_required = true;
    core.config.enforce_passwords = false;
    let mut config = super::config::ServerConfig::default();
    config.op_password_required = true;
    config.enforce_passwords = false;

    let (mut client, mut sender) = io_test_client_pair(1);
    client.authenticated = false;
    let mut clients = HashMap::from([(1, client)]);
    let mut host = None;
    sender
        .write_all(&ClientPacket::Handshake { protocol_version: PROTOCOL_VERSION, nickname: "Guest".into(), platform: "linux".into(), client_version: "abc1234".into(), connection_type: "tcp".into() }.serialize())
        .unwrap();
    let _ = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    sender
        .write_all(&ClientPacket::OpAuthResponse { has_password: false, payload: [0u8; 32] }.serialize())
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&1].authenticated);
}

#[test]
fn handshake_records_and_sanitizes_client_version_platform_and_connection_type() {
    use crate::features::net::protocol::{ClientPacket, PROTOCOL_VERSION};
    use std::collections::HashMap;
    use std::io::Write;

    let mut core = io_test_core();
    let mut config = super::config::ServerConfig::default();
    config.op_password_required = false;

    let (mut client, mut sender) = io_test_client_pair(7);
    let addr = client.addr;
    client.authenticated = false;
    let mut clients = HashMap::from([(7, client)]);
    let mut host = None;
    sender
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "BrowserPlayer".to_string(),
                platform: "web\nfake".to_string(),
                client_version: "  9f8e7d6\r\n  ".to_string(),
                connection_type: "wss-relay".to_string(),
            }
            .serialize(),
        )
        .unwrap();
    let inputs = super::client_io::read_client_packets(&mut clients, &mut core, &config, false, &mut host, &[]);
    assert!(inputs.disconnected_clients.is_empty());
    assert!(clients[&7].authenticated);
    assert_eq!(clients[&7].client_version, "9f8e7d6");
    assert_eq!(clients[&7].platform, "webfake");
    assert_eq!(clients[&7].connection_type, "wss-relay");

    let log_line = super::client_io::format_client_login_log(
        &clients[&7].nickname,
        7,
        addr,
        &clients[&7].client_version,
        &clients[&7].platform,
        &clients[&7].connection_type,
        0,
        0,
    );
    assert!(log_line.contains("version=9f8e7d6"));
    assert!(log_line.contains("platform=webfake"));
    assert!(log_line.contains("connection=wss-relay"));
    assert_eq!(super::client_io::sanitize_client_meta(" \r\n\t ", 24), "unknown");
}
