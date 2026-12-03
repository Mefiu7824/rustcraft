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
    };
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 98765,
            time_of_day: 42.0,
            spawn_pos: (3.5, 65.0, -2.5),
            blocks: vec![(3, 10, -2, BlockId::Stone.to_u8())],
            mobs: vec![initial_mob.clone()],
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
                    let (blocks, _) = crate::features::world::decode_chunk_payload(&compressed).unwrap();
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
    assert_eq!(replicated_host.yaw, 0.3);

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
                let (blocks, _) = crate::features::world::decode_chunk_payload(&compressed).unwrap();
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
