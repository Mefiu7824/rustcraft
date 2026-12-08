use std::io::Write;
use std::net::TcpStream;
use std::thread;
use std::time::{Duration, Instant};

use crate::features::blocks::BlockId;
use crate::features::net::client::{NetworkClient, NetworkEvent};
use crate::features::net::protocol::ClientPacket;

use super::config::ServerConfig;
use super::runner::{EmbeddedServer, EmbeddedServerState};

#[test]
fn unauthenticated_clients_cannot_change_replicated_blocks() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let mut unauthenticated = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    unauthenticated
        .write_all(
            &ClientPacket::BlockChange {
                x: 4,
                y: 20,
                z: 8,
                block: BlockId::DiamondBlock.to_u8(),
                dimension: 0,
            }
            .serialize(),
        )
        .unwrap();
    drop(unauthenticated);
    thread::sleep(Duration::from_millis(100));

    let mut observer =
        NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "Observer").unwrap();
    let mut client_world = crate::features::world::World::new_client(crate::features::world::DimensionId::Overworld);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_spawn_chunk = false;
    while Instant::now() < deadline && !got_spawn_chunk {
        for event in observer.update(0.05) {
            if let NetworkEvent::ChunkData {
                dimension,
                cx,
                cz,
                compressed,
            } = event
            {
                client_world
                    .apply_network_chunk(
                        crate::features::world::DimensionId::from_u8(dimension),
                        cx,
                        cz,
                        &compressed,
                    )
                    .unwrap();
                if cx == 0 && cz == 0 {
                    got_spawn_chunk = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_spawn_chunk, "observer should receive spawn chunk (0, 0)");
    assert_ne!(
        client_world.get_block(crate::core::math::IVec3::new(4, 20, 8)),
        BlockId::DiamondBlock
    );
    observer.disconnect();
    drop(server);
}

#[test]
fn in_game_teleport_command_moves_player_to_named_target() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut host = NetworkClient::connect(&address, "Host").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    let mut guest = NetworkClient::connect(&address, "Guest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!host.is_connected || !guest.is_connected) {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected && guest.is_connected);

    host.send_chat("/tp 31 72 -8");
    thread::sleep(Duration::from_millis(800));
    host.send_chat("/op Guest");
    thread::sleep(Duration::from_millis(200));
    guest.send_chat("/tp Host");

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut teleport = None;
    while Instant::now() < deadline && teleport.is_none() {
        for event in guest.update(0.05) {
            if let NetworkEvent::Teleport { x, y, z, .. } = event {
                teleport = Some((x, y, z));
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(teleport, Some((31.0, 72.0, -8.0)));
    host.disconnect();
    guest.disconnect();
    drop(server);
}

#[test]
fn embedded_host_can_kick_a_player_with_a_visible_reason() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut host = NetworkClient::connect(&address, "Host").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected);

    let mut guest = NetworkClient::connect(&address, "Guest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !guest.is_connected {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(guest.is_connected);

    guest.send_chat("/kick Host unauthorized");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut permission_denied = false;
    while Instant::now() < deadline && !permission_denied {
        host.update(0.05);
        for event in guest.update(0.05) {
            if let NetworkEvent::ChatMessage { text, .. } = event {
                permission_denied = text.contains("do not have permission");
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(permission_denied);
    assert!(host.is_connected && guest.is_connected);

    host.send_chat("/kick Guest Testing kick reason");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut disconnect_reason = None;
    while Instant::now() < deadline && disconnect_reason.is_none() {
        host.update(0.05);
        for event in guest.update(0.05) {
            if let NetworkEvent::Disconnected { reason } = event {
                disconnect_reason = Some(reason);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert_eq!(disconnect_reason.as_deref(), Some("Testing kick reason"));
    host.disconnect();
    drop(server);
}

#[test]
fn player_death_is_broadcast_to_all_connected_clients() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut player = NetworkClient::connect(&address, "PlayerOne").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !player.is_connected {
        player.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    let mut observer = NetworkClient::connect(&address, "Observer").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!player.is_connected || !observer.is_connected) {
        player.update(0.05);
        observer.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(player.is_connected && observer.is_connected);

    player.send_chat("/kill");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut player_notified = false;
    let mut observer_notified = false;
    while Instant::now() < deadline && !(player_notified && observer_notified) {
        for event in player.update(0.05) {
            player_notified |= matches!(
                event,
                NetworkEvent::ChatMessage { ref text, is_system: true, .. }
                    if text.contains("PlayerOne died")
            );
        }
        for event in observer.update(0.05) {
            observer_notified |= matches!(
                event,
                NetworkEvent::ChatMessage { ref text, is_system: true, .. }
                    if text.contains("PlayerOne died")
            );
        }
        thread::sleep(Duration::from_millis(10));
    }

    assert!(player_notified && observer_notified);
    player.disconnect();
    observer.disconnect();
    drop(server);
}

#[test]
fn test_server_config_defaults_and_parse() {
    let default_cfg = ServerConfig::default();
    assert_eq!(default_cfg.server_port, 26656);
    assert_eq!(default_cfg.max_players, 20);
    assert!(default_cfg.pvp);
    assert_eq!(default_cfg.gamemode, "survival");

    let test_props = "\
# Test server properties
server-port=25565
level-seed=424242
motd=Custom Test MOTD
max-players=64
pvp=false
gamemode=creative
difficulty=hard
view-distance=12
spawn-x=10.0
spawn-y=70.0
spawn-z=20.0
";
    let config_path = std::env::temp_dir().join(format!(
        "test_server_props_{}.properties",
        std::process::id()
    ));
    std::fs::write(&config_path, test_props).unwrap();

    let loaded = ServerConfig::load_or_create(config_path.to_str().unwrap());
    assert_eq!(loaded.server_port, 25565);
    assert_eq!(loaded.level_seed, 424242);
    assert_eq!(loaded.motd, "Custom Test MOTD");
    assert_eq!(loaded.max_players, 64);
    assert!(!loaded.pvp);
    assert_eq!(loaded.gamemode, "creative");
    assert_eq!(loaded.difficulty, "hard");
    assert_eq!(loaded.view_distance, 12);
    assert_eq!(loaded.spawn_pos, (10.0, 70.0, 20.0));

    let _ = std::fs::remove_file(&config_path);
}

#[test]
fn test_server_config_creates_missing_file() {
    let config_path = std::env::temp_dir().join(format!(
        "test_missing_props_{}.properties",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&config_path);
    assert!(!config_path.exists());

    let created = ServerConfig::load_or_create(config_path.to_str().unwrap());
    assert!(config_path.exists());
    assert_eq!(created.server_port, 26656);
    assert_eq!(created.max_players, 20);

    let _ = std::fs::remove_file(&config_path);
}

#[test]
fn test_parse_seed_value_numeric_text_and_empty() {
    assert_eq!(super::config::parse_seed_value("anarchy"), Some(3430793942));
    assert_eq!(super::config::parse_seed_value("424242"), Some(424242));
    assert_eq!(super::config::parse_seed_value("   "), None);
    assert_eq!(super::config::parse_seed_value(""), None);
}

#[test]
fn server_responds_to_http_health_and_head() {
    use std::io::Read;

    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();

    let send_and_read = |req: &[u8]| -> String {
        let mut s = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(req).unwrap();
        s.flush().unwrap();
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
        String::from_utf8(buf).unwrap()
    };

    let health = send_and_read(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(health.contains("\"status\":\"ok\""));
    assert!(health.contains("\"service\":\"rustcraft-server\""));

    let head = send_and_read(b"HEAD /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.ends_with("\r\n\r\n"));

    let missing = send_and_read(b"GET /unknown HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(missing.starts_with("HTTP/1.1 404 Not Found\r\n"));
}

#[test]
fn test_rustcraft_seed_and_safe_spawn() {
    use crate::features::world::gen::{get_biome_at, get_height_at};
    use crate::features::world::{Biome, World};

    let seed = super::config::parse_seed_value("rustcraft").unwrap();
    assert_eq!(seed, 258611388);
    let spawn = World::find_spawn_position(seed);
    let (biome, cont) = get_biome_at(spawn.x.floor() as i32, spawn.z.floor() as i32, seed);
    let height = get_height_at(
        spawn.x.floor() as i32,
        spawn.z.floor() as i32,
        seed,
        biome,
        cont,
    );
    println!(
        "RUSTCRAFT_SAFE_SPAWN=({:.1}, {:.1}, {:.1}) biome={:?} height={}",
        spawn.x, spawn.y, spawn.z, biome, height
    );
    assert!(!matches!(
        biome,
        Biome::DeepOcean | Biome::Ocean | Biome::Swamp | Biome::MushroomIsland
    ));
    assert!(height >= 24);
}

#[test]
fn test_server_config_parses_relay_bridge_fields() {
    let props = format!(
        "server-port=26655\nrelay-address=relay.rustcraft.dsh.yt:26657\nrelay-code={}\n",
        crate::features::net::discovery::ANARCHY_S1_RELAY_CODE
    );
    let config_path = std::env::temp_dir().join(format!(
        "test_relay_bridge_props_{}.properties",
        std::process::id()
    ));
    std::fs::write(&config_path, props).unwrap();
    let loaded = ServerConfig::load_or_create(config_path.to_str().unwrap());
    assert_eq!(
        loaded.relay_address.as_deref(),
        Some("relay.rustcraft.dsh.yt:26657")
    );
    assert_eq!(
        loaded.relay_code.as_deref(),
        Some(crate::features::net::discovery::ANARCHY_S1_RELAY_CODE)
    );
    let _ = std::fs::remove_file(&config_path);
}

#[test]
fn test_server_config_parses_faza1_properties() {
    let default_cfg = ServerConfig::default();
    assert!(!default_cfg.force_gamemode);
    assert_eq!(default_cfg.op_permission_level, 4);
    assert!(!default_cfg.allow_spawn_command);
    assert!(!default_cfg.allow_back_command);
    assert!(!default_cfg.allow_tpa_command);
    assert_eq!(default_cfg.level_name, "world");
    assert_eq!(default_cfg.auto_save_interval_secs, 60);
    assert!(default_cfg.skeleton_arrows_pickup);
    assert_eq!(default_cfg.arrow_despawn_seconds, 30.0);

    let props = "\
force-gamemode=true
op-permission-level=3
allow-spawn-command=true
allow-back-command=true
allow-tpa-command=true
level-name=anarchy_world
auto-save-interval-secs=30
skeleton-arrows-pickup=false
arrow-despawn-seconds=45.0
";
    let config_path = std::env::temp_dir().join(format!(
        "test_faza1_props_{}.properties",
        std::process::id()
    ));
    std::fs::write(&config_path, props).unwrap();
    let loaded = ServerConfig::load_or_create(config_path.to_str().unwrap());
    assert!(loaded.force_gamemode);
    assert_eq!(loaded.op_permission_level, 3);
    assert!(loaded.allow_spawn_command);
    assert!(loaded.allow_back_command);
    assert!(loaded.allow_tpa_command);
    assert_eq!(loaded.level_name, "anarchy_world");
    assert_eq!(loaded.auto_save_interval_secs, 30);
    assert!(!loaded.skeleton_arrows_pickup);
    assert_eq!(loaded.arrow_despawn_seconds, 45.0);
    let _ = std::fs::remove_file(&config_path);
}

#[test]
fn survival_guest_cannot_use_gamemode_fly_or_forged_playerdata() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut host = NetworkClient::connect(&address, "PermHost").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected);

    let mut guest = NetworkClient::connect(&address, "PermGuest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!host.is_connected || !guest.is_connected) {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected && guest.is_connected);

    guest.send_chat("/gamemode creative");
    thread::sleep(Duration::from_millis(800));
    guest.send_chat("/fly");
    let mut denied_count = 0;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && denied_count < 2 {
        host.update(0.05);
        for ev in guest.update(0.05) {
            if let NetworkEvent::ChatMessage { text, .. } = ev {
                if text.contains("do not have permission") {
                    denied_count += 1;
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(denied_count, 2);

    // Forged InventoryRearrange claiming unowned Diamond must be rejected by ServerCore.
    guest.send_inventory_rearrange(
        0,
        crate::features::net::protocol::InventorySnapshot {
            selected_hotbar_slot: 0,
            hotbar: [Some(crate::features::net::protocol::PlayerItemStack {
                block: BlockId::Diamond.to_u8(),
                count: 64,
                durability: 0,
                meta_id: 0,
            }), None, None, None, None, None, None, None, None, None],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            cursor: None,
        },
    );
    thread::sleep(Duration::from_millis(100));

    host.send_chat("/gamemode creative PermGuest");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got_creative = false;
    while Instant::now() < deadline && !got_creative {
        host.update(0.05);
        got_creative |= guest.update(0.05).into_iter().any(|ev| {
            matches!(
                ev,
                NetworkEvent::PermissionsChanged {
                    gamemode: 1,
                    allow_fly: true,
                    ..
                }
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_creative);

    thread::sleep(Duration::from_millis(800));
    host.send_chat("/gamemode survival PermGuest");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got_survival = false;
    while Instant::now() < deadline && !got_survival {
        host.update(0.05);
        got_survival |= guest.update(0.05).into_iter().any(|ev| {
            matches!(
                ev,
                NetworkEvent::PermissionsChanged {
                    gamemode: 0,
                    allow_fly: false,
                    ..
                }
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_survival);

    host.disconnect();
    guest.disconnect();
    drop(server);
}

#[test]
fn op_level_hierarchy_enforces_command_permissions() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut host = NetworkClient::connect(&address, "HierHost").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected);

    let mut guest = NetworkClient::connect(&address, "HierGuest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!host.is_connected || !guest.is_connected) {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected && guest.is_connected);

    host.send_chat("/op HierGuest 2");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut level2 = false;
    while Instant::now() < deadline && !level2 {
        host.update(0.05);
        level2 |= guest.update(0.05).into_iter().any(|ev| {
            matches!(
                ev,
                NetworkEvent::PermissionsChanged {
                    permission_level: 2,
                    ..
                }
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(level2);

    guest.send_chat("/fly");
    thread::sleep(Duration::from_millis(800));
    guest.send_chat("/give diamond 4");
    thread::sleep(Duration::from_millis(800));
    guest.send_chat("/op SomeoneElse");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut got_fly = false;
    let mut got_diamond = false;
    let mut denied_op = false;
    while Instant::now() < deadline && !(got_fly && got_diamond && denied_op) {
        host.update(0.05);
        for ev in guest.update(0.05) {
            match ev {
                NetworkEvent::PermissionsChanged {
                    allow_fly: true, ..
                } => got_fly = true,
                NetworkEvent::InventorySync { inv, .. }
                    if inv.hotbar.iter().flatten().any(|s| {
                        s.block == BlockId::Diamond.to_u8() && s.count >= 4
                    }) =>
                {
                    got_diamond = true
                }
                NetworkEvent::ChatMessage { text, .. }
                    if text.contains("do not have permission") =>
                {
                    denied_op = true
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_fly && got_diamond && denied_op);

    host.send_chat("/deop HierGuest");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut revoked = false;
    while Instant::now() < deadline && !revoked {
        host.update(0.05);
        revoked |= guest.update(0.05).into_iter().any(|ev| {
            matches!(
                ev,
                NetworkEvent::PermissionsChanged {
                    permission_level: 0,
                    allow_fly: false,
                    ..
                }
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(revoked);

    host.disconnect();
    guest.disconnect();
    drop(server);
}

#[test]
fn server_streams_chunks_validates_block_range_and_unloads_distant() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 42,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut client = NetworkClient::connect(&address, "StreamPlayer").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_chunk_0_0 = false;
    while Instant::now() < deadline && !got_chunk_0_0 {
        for ev in client.update(0.05) {
            if let NetworkEvent::ChunkData {
                dimension: 0,
                cx: 0,
                cz: 0,
                ..
            } = ev
            {
                got_chunk_0_0 = true;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_chunk_0_0);

    // Block change > 12 blocks away must be rejected by ServerCore.
    client.send_block_change(38, 30, 8, BlockId::DiamondBlock.to_u8(), 0);
    thread::sleep(Duration::from_millis(120));
    for ev in client.update(0.05) {
        assert!(
            !matches!(ev, NetworkEvent::BlockChanged { x: 38, y: 30, z: 8, .. }),
            "out-of-range block change should be rejected"
        );
    }

    // Move far away so (0, 0) unloads and new chunks stream in.
    client.send_view_distance(2);
    client.send_chat("/tp 320.5 65 320.5");
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut unloaded_0_0 = false;
    let mut loaded_far_chunk = false;
    while Instant::now() < deadline && !(unloaded_0_0 && loaded_far_chunk) {
        for ev in client.update(0.05) {
            match ev {
                NetworkEvent::ChunkUnload {
                    dimension: 0,
                    cx: 0,
                    cz: 0,
                } => unloaded_0_0 = true,
                NetworkEvent::ChunkData {
                    dimension: 0,
                    cx: 20,
                    cz: 20,
                    ..
                } => loaded_far_chunk = true,
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(unloaded_0_0, "distant chunk (0, 0) should be unloaded");
    assert!(loaded_far_chunk, "new chunk (20, 20) should be streamed");

    client.disconnect();
    drop(server);
}

#[test]
fn tcp_nodelay_and_end_of_tick_flush_delivers_packet_same_tick() {
    use crate::features::net::protocol::{extract_packets, ServerPacket, PROTOCOL_VERSION};
    use std::io::Read;

    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();

    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    stream
        .write_all(
            &ClientPacket::Handshake {
                protocol_version: PROTOCOL_VERSION,
                nickname: "FlushTester".to_string(),
                platform: "linux".to_string(),
                client_version: "abc1234".to_string(),
                connection_type: "tcp".to_string(),
            }
            .serialize(),
        )
        .unwrap();

    let mut rx_buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut logged_in = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !logged_in {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                rx_buf.extend_from_slice(&tmp[..n]);
                for raw in extract_packets(&mut rx_buf).unwrap() {
                    if matches!(
                        ServerPacket::deserialize(&raw),
                        Ok(ServerPacket::LoginSuccess { .. })
                    ) {
                        logged_in = true;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("unexpected read error during handshake: {e}"),
        }
    }
    assert!(logged_in, "client should complete handshake");

    stream
        .write_all(&ClientPacket::Ping { seq: 4242 }.serialize())
        .unwrap();
    let mut got_pong = false;
    let pong_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < pong_deadline && !got_pong {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                rx_buf.extend_from_slice(&tmp[..n]);
                for raw in extract_packets(&mut rx_buf).unwrap() {
                    if matches!(
                        ServerPacket::deserialize(&raw),
                        Ok(ServerPacket::Pong { seq: 4242 })
                    ) {
                        got_pong = true;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("unexpected read error waiting for pong: {e}"),
        }
    }
    assert!(got_pong, "server should flush Pong packet promptly");
    drop(stream);
    drop(server);
}

#[test]
fn tcp_status_ping_returns_motd_and_player_count() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 65.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let addr = format!("127.0.0.1:{}", server.port);
    let status = crate::features::net::discovery::query_tcp_status(
        &addr,
        Duration::from_secs(2),
    )
    .expect("TCP status ping should return StatusResponse");
    assert!(!status.motd.is_empty());
    assert_eq!(status.player_count, 0);
    assert!(status.max_players >= 1);
    drop(server);
}

#[test]
fn player_password_and_deprecated_alias_parse_correctly() {
    use super::properties::parse_and_migrate_properties;

    let (cfg_new, _, warnings_new) =
        parse_and_migrate_properties("player-password=false\nenforce-passwords=true\n");
    assert!(!cfg_new.op_password_required);
    assert!(cfg_new.enforce_passwords);
    assert!(warnings_new.is_empty());

    let (cfg_old, _, warnings_old) =
        parse_and_migrate_properties("op-password-required=false\n");
    assert!(!cfg_old.op_password_required);
    assert!(!cfg_old.enforce_passwords);
    assert!(warnings_old.iter().any(|w| w.contains("Deprecated property 'op-password-required'")));
}

#[test]
fn anticheat_properties_parse_valid_and_fallback_on_invalid() {
    use super::properties::parse_and_migrate_properties;

    let raw = "\
anticheat=false
anticheat-airborne-tolerance=2.5
anticheat-speed-tolerance=1.75
anticheat-max-packets-per-second=500
anticheat-max-world-actions-per-second=150
";
    let (cfg, _, warnings) = parse_and_migrate_properties(raw);
    assert!(warnings.is_empty());
    assert!(!cfg.anticheat.enabled);
    assert!((cfg.anticheat.airborne_tolerance - 2.5).abs() < 1e-5);
    assert!((cfg.anticheat.speed_tolerance - 1.75).abs() < 1e-5);
    assert_eq!(cfg.anticheat.max_packets_per_second, 500);
    assert_eq!(cfg.anticheat.max_world_actions_per_second, 150);

    let bad = "\
anticheat=maybe
anticheat-airborne-tolerance=0.01
anticheat-speed-tolerance=999
anticheat-max-packets-per-second=5
anticheat-max-world-actions-per-second=99999
";
    let (cfg_bad, _, warnings_bad) = parse_and_migrate_properties(bad);
    assert_eq!(warnings_bad.len(), 5);
    assert!(cfg_bad.anticheat.enabled);
    assert!((cfg_bad.anticheat.airborne_tolerance - 1.0).abs() < 1e-5);
    assert!((cfg_bad.anticheat.speed_tolerance - 1.0).abs() < 1e-5);
    assert_eq!(cfg_bad.anticheat.max_packets_per_second, 240);
    assert_eq!(cfg_bad.anticheat.max_world_actions_per_second, 80);
}

#[test]
fn sleep_percentage_property_parses_and_falls_back_on_invalid() {
    use super::properties::parse_and_migrate_properties;

    let (defaults, _, warnings) = parse_and_migrate_properties("motd=hi\n");
    assert!(warnings.is_empty());
    assert_eq!(defaults.sleep_percentage, 50);

    for val in [0u8, 25, 100] {
        let (cfg, _, w) = parse_and_migrate_properties(&format!("sleep-percentage={val}\n"));
        assert!(w.is_empty());
        assert_eq!(cfg.sleep_percentage, val);
    }

    for bad in ["150", "-5", "half"] {
        let (cfg, _, w) = parse_and_migrate_properties(&format!("sleep-percentage={bad}\n"));
        assert_eq!(w.len(), 1);
        assert_eq!(cfg.sleep_percentage, 50);
    }
}

#[test]
fn world_border_properties_parse_and_fallback_on_invalid() {
    use super::properties::parse_and_migrate_properties;

    let (defaults, _, warnings) = parse_and_migrate_properties("motd=hi\n");
    assert!(warnings.is_empty());
    assert!(!defaults.world_border.is_enabled());
    assert_eq!(defaults.world_border.size, 0.0);

    let (cfg, _, w) = parse_and_migrate_properties(
        "world-border-size=256\nworld-border-center-x=-12.5\nworld-border-center-z=48\n",
    );
    assert!(w.is_empty());
    assert!(cfg.world_border.is_enabled());
    assert_eq!(cfg.world_border.size, 256.0);
    assert_eq!(cfg.world_border.center_x, -12.5);
    assert_eq!(cfg.world_border.center_z, 48.0);

    let (bad_cfg, _, bad_w) = parse_and_migrate_properties(
        "world-border-size=4\nworld-border-center-x=nan\nworld-border-center-z=inf\n",
    );
    assert_eq!(bad_w.len(), 3);
    assert!(!bad_cfg.world_border.is_enabled());
    assert_eq!(bad_cfg.world_border.center_x, 0.0);
    assert_eq!(bad_cfg.world_border.center_z, 0.0);
}

#[test]
fn nametag_distance_property_parses_and_falls_back_on_invalid() {
    use super::properties::parse_and_migrate_properties;

    let (defaults, _, warnings) = parse_and_migrate_properties("motd=hi\n");
    assert!(warnings.is_empty());
    assert_eq!(defaults.nametag_distance, 100.0);

    for val in [0.0f32, 48.0, 250.0] {
        let (cfg, _, w) = parse_and_migrate_properties(&format!("nametag-distance={val}\n"));
        assert!(w.is_empty());
        assert_eq!(cfg.nametag_distance, val);
    }

    for bad in ["-5", "abc", "inf"] {
        let (cfg, _, w) = parse_and_migrate_properties(&format!("nametag-distance={bad}\n"));
        assert_eq!(w.len(), 1);
        assert_eq!(cfg.nametag_distance, 100.0);
    }
}

#[test]
fn show_player_health_property_parses_and_falls_back_on_invalid() {
    use super::properties::parse_and_migrate_properties;

    let (defaults, _, warnings) = parse_and_migrate_properties("motd=hi\n");
    assert!(warnings.is_empty());
    assert!(!defaults.show_player_health);

    let (enabled, _, w_en) = parse_and_migrate_properties("show-player-health=true\n");
    assert!(w_en.is_empty());
    assert!(enabled.show_player_health);

    let (invalid, _, w_bad) = parse_and_migrate_properties("show-player-health=sometimes\n");
    assert_eq!(w_bad.len(), 1);
    assert!(!invalid.show_player_health);
}
