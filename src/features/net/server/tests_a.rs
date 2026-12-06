use std::thread;
use std::time::{Duration, Instant};

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::client::{NetworkClient, NetworkEvent};
use crate::features::net::protocol::{MobSyncEntry, PlayerData, PlayerItemStack};

use super::commands_chat::parse_time_value;
use super::config::{load_player_data, player_data_path, save_player_data};
use super::runner::{EmbeddedServer, EmbeddedServerState};

#[test]
fn player_data_is_persisted_by_case_insensitive_nickname() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let data_dir = std::env::temp_dir().join(format!(
        "rustcraft_playerdata_{}_{}",
        std::process::id(),
        unique
    ));
    let data = PlayerData {
        x: 12.5,
        y: 70.0,
        z: -6.0,
        health: 16.0,
        max_health: 20.0,
        hunger: 14.0,
        max_hunger: 20.0,
        saturation: 2.0,
        exhaustion: 1.0,
        air: 18.0,
        selected_hotbar_slot: 2,
        hotbar: [Some(PlayerItemStack {
            block: BlockId::Diamond.to_u8(),
            count: 5,
            durability: 42,
            meta_id: 0,
        }); 10],
        main: [None; 27],
        armor: [None; 4],
        offhand: None,
        spawn_point: Some((3, 64, 8)),
        dimension: 0,
        gamemode: 0,
    };

    save_player_data(&data_dir, "RelayUser", &data).unwrap();
    assert_eq!(load_player_data(&data_dir, "relayuser").unwrap(), Some(data));
    assert_eq!(load_player_data(&data_dir, "AnotherUser").unwrap(), None);
    std::fs::remove_file(player_data_path(&data_dir, "RelayUser")).unwrap();
    std::fs::remove_dir(&data_dir).unwrap();
}

#[test]
fn legacy_v4_player_data_migrates_cleanly_to_v5() {
    use crate::features::net::protocol::PacketWriter;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let data_dir = std::env::temp_dir().join(format!(
        "rustcraft_playerdata_v4_{}_{}",
        std::process::id(),
        unique
    ));
    std::fs::create_dir_all(&data_dir).unwrap();

    let expected = PlayerData {
        x: 12.5,
        y: 70.0,
        z: -6.0,
        health: 16.0,
        max_health: 20.0,
        hunger: 14.0,
        max_hunger: 20.0,
        saturation: 2.0,
        exhaustion: 1.0,
        air: 18.0,
        selected_hotbar_slot: 2,
        hotbar: [Some(PlayerItemStack {
            block: BlockId::Diamond.to_u8(),
            count: 5,
            durability: 42,
            meta_id: 0,
        }); 10],
        main: [None; 27],
        armor: [None; 4],
        offhand: None,
        spawn_point: Some((3, 64, 8)),
        dimension: 0,
        gamemode: 0,
    };

    // Strip the 2 trailing v5 bytes (dimension, gamemode) from a serialized PlayerData record.
    let mut v5_bytes = crate::features::net::protocol::encode_player_data_record(&expected);
    let legacy_payload_len = (v5_bytes.len() - 4 - 2) as u32;
    let mut v4_bytes = Vec::with_capacity(v5_bytes.len() - 2);
    v4_bytes.extend_from_slice(&legacy_payload_len.to_le_bytes());
    v4_bytes.extend_from_slice(&v5_bytes[4..v5_bytes.len() - 2]);
    let _ = &mut v5_bytes;
    let _ = PacketWriter::new(0x0A);

    std::fs::write(player_data_path(&data_dir, "LegacyUser"), &v4_bytes).unwrap();
    let loaded = load_player_data(&data_dir, "legacyuser").unwrap();
    assert_eq!(loaded, Some(expected));

    std::fs::remove_file(player_data_path(&data_dir, "LegacyUser")).unwrap();
    std::fs::remove_dir(&data_dir).unwrap();
}

#[test]
fn server_updates_player_list_with_measured_ping() {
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
    let mut client =
        NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "PingTest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && client.ping_ms == 0 {
        client.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }

    assert!(client.is_connected);
    assert!(client.ping_ms > 0);
    client.disconnect();
    drop(server);
}

#[test]
fn authoritative_mob_attacks_damage_and_replicate_health() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 120.0,
            spawn_pos: (8.5, 48.0, 8.5),
            blocks: Vec::new(),
            mobs: vec![MobSyncEntry {
                id: 7,
                kind: MobKind::Zombie as u8,
                x: 9.0,
                y: 48.0,
                z: 8.5,
                yaw: 0.0,
                health: 20.0,
                is_dead: false,
                walk_phase: 0.0,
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
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut observer = NetworkClient::connect(&address, "Observer").unwrap();
    let mut attacker = NetworkClient::connect(&address, "Attacker").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!observer.is_connected || !attacker.is_connected) {
        observer.update(0.05);
        attacker.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(observer.is_connected && attacker.is_connected);

    attacker.send_attack_mob(7, 6.5);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut observer_saw_hit = false;
    let mut attacker_saw_hit = false;
    while Instant::now() < deadline && (!observer_saw_hit || !attacker_saw_hit) {
        for event in observer.update(0.05) {
            if let NetworkEvent::MobSnapshot { mobs } = event {
                observer_saw_hit |= mobs.iter().any(|m| m.id == 7 && m.health < 20.0);
            }
        }
        for event in attacker.update(0.05) {
            if let NetworkEvent::MobSnapshot { mobs } = event {
                attacker_saw_hit |= mobs.iter().any(|m| m.id == 7 && m.health < 20.0);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(observer_saw_hit, "observer should see server-authoritative mob damage");
    assert!(attacker_saw_hit, "attacker should see updated mob snapshot from server");

    observer.disconnect();
    attacker.disconnect();
    drop(server);
}

#[test]
fn authoritative_mob_spawns_require_permission_and_replicate() {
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
    let mut host = NetworkClient::connect(&address, "SpawnHost").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected);

    let mut guest = NetworkClient::connect(&address, "SpawnGuest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !guest.is_connected {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected && guest.is_connected);

    let spawn_pos = Vec3::new(9.0, 65.0, 8.5);
    guest.send_spawn_mob(MobKind::Zombie, spawn_pos);
    let deny_deadline = Instant::now() + Duration::from_secs(2);
    let mut spawn_denied = false;
    while Instant::now() < deny_deadline && !spawn_denied {
        for event in host.update(0.05) {
            if let NetworkEvent::MobSnapshot { mobs } = event {
                assert!(
                    !mobs.iter().any(|m| {
                        m.kind == MobKind::Zombie as u8
                            && (m.x - spawn_pos.x).abs() < 1.0
                            && (m.z - spawn_pos.z).abs() < 1.0
                    }),
                    "unauthorized survival guest must not spawn mob"
                );
            }
        }
        spawn_denied |= guest.update(0.05).into_iter().any(|e| {
            matches!(
                e,
                NetworkEvent::ChatMessage { text, is_system: true, .. }
                    if text.contains("do not have permission to spawn mobs")
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(spawn_denied, "guest should be notified when spawn is denied");

    host.send_chat("/op SpawnGuest");
    let op_deadline = Instant::now() + Duration::from_secs(2);
    let mut got_op = false;
    while Instant::now() < op_deadline && !got_op {
        host.update(0.05);
        got_op |= guest.update(0.05).into_iter().any(|e| {
            matches!(e, NetworkEvent::PermissionsChanged { permission_level, .. } if permission_level >= 2)
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(got_op, "guest should receive op permission update");

    guest.send_spawn_mob(MobKind::Zombie, spawn_pos);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut host_saw_spawn = false;
    let mut guest_saw_spawn = false;
    while Instant::now() < deadline && (!host_saw_spawn || !guest_saw_spawn) {
        for event in host.update(0.05) {
            if let NetworkEvent::MobSnapshot { mobs } = event {
                host_saw_spawn |= mobs.iter().any(|m| {
                    m.kind == MobKind::Zombie as u8
                        && (m.x - spawn_pos.x).abs() < 1.0
                        && (m.z - spawn_pos.z).abs() < 1.0
                });
            }
        }
        for event in guest.update(0.05) {
            if let NetworkEvent::MobSnapshot { mobs } = event {
                guest_saw_spawn |= mobs.iter().any(|m| {
                    m.kind == MobKind::Zombie as u8
                        && (m.x - spawn_pos.x).abs() < 1.0
                        && (m.z - spawn_pos.z).abs() < 1.0
                });
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host_saw_spawn && guest_saw_spawn, "server-spawned mob should replicate to all clients");

    host.disconnect();
    guest.disconnect();
    drop(server);
}

#[test]
fn in_game_time_set_command_syncs_all_clients() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 42.0,
            spawn_pos: (8.5, 48.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut host = NetworkClient::connect(&address, "TimeHost").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !host.is_connected {
        host.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    let mut guest = NetworkClient::connect(&address, "TimeGuest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (!host.is_connected || !guest.is_connected) {
        host.update(0.05);
        guest.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(host.is_connected && guest.is_connected);

    host.send_chat("/time set day");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut host_synced = false;
    let mut guest_synced = false;
    while Instant::now() < deadline && !(host_synced && guest_synced) {
        host_synced |= host.update(0.05).into_iter().any(|event| {
            matches!(event, NetworkEvent::TimeSync { time_of_day } if time_of_day == 120.0)
        });
        guest_synced |= guest.update(0.05).into_iter().any(|event| {
            matches!(event, NetworkEvent::TimeSync { time_of_day } if time_of_day == 120.0)
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        host_synced && guest_synced,
        "server should broadcast the requested time"
    );

    host.disconnect();
    guest.disconnect();
    drop(server);
}

#[test]
fn in_game_tps_command_reports_server_metrics_to_requesting_client() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 1,
            time_of_day: 42.0,
            spawn_pos: (8.5, 48.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();
    let address = format!("127.0.0.1:{}", server.port);
    let mut client = NetworkClient::connect(&address, "TpsGuest").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !client.is_connected {
        client.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(client.is_connected);

    client.send_chat("/tps");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut received_metrics = false;
    while Instant::now() < deadline && !received_metrics {
        received_metrics = client.update(0.05).into_iter().any(|event| {
            matches!(
                event,
                NetworkEvent::ChatMessage { text, is_system: true, .. }
                    if text.contains("Server TPS:") && text.contains("MSPT:")
            )
        });
        thread::sleep(Duration::from_millis(10));
    }
    assert!(received_metrics, "server should respond with TPS and MSPT");

    client.disconnect();
    drop(server);
}

#[test]
fn time_values_accept_named_and_numeric_ticks() {
    assert_eq!(parse_time_value("day"), Some(120.0));
    assert_eq!(parse_time_value("noon"), Some(240.0));
    assert_eq!(parse_time_value("night"), Some(360.0));
    assert_eq!(parse_time_value("midnight"), Some(0.0));
    assert_eq!(parse_time_value("12000"), Some(240.0));
    assert_eq!(parse_time_value("NaN"), None);
}
