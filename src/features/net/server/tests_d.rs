use std::thread;
use std::time::{Duration, Instant};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::client::{NetworkClient, NetworkEvent};

use super::runner::{EmbeddedServer, EmbeddedServerState};

fn connect_and_wait_chunk(port: u16, nickname: &str) -> NetworkClient {
    let mut client = NetworkClient::connect(&format!("127.0.0.1:{port}"), nickname).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_chunk = false;
    while Instant::now() < deadline && (!client.is_connected || !got_chunk) {
        for ev in client.update(0.05) {
            if let NetworkEvent::ChunkData {
                dimension: 0,
                cx: 0,
                cz: 0,
                ..
            } = ev
            {
                got_chunk = true;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client.is_connected && got_chunk,
        "client '{nickname}' should log in and receive spawn chunk (0, 0)"
    );
    client
}

#[test]
fn authoritative_portal_ignite_prestream_late_sync_and_removal() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 42.0, 10.0),
            blocks: Vec::new(),
            mobs: Vec::new(),
        },
    )
    .unwrap();

    let mut client_a = connect_and_wait_chunk(server.port, "PortalA");
    let mut client_b = connect_and_wait_chunk(server.port, "PortalB");

    client_a.send_position(Vec3::new(8.5, 42.0, 10.0), 0.0, 0.0, false, false, 0);
    client_b.send_position(Vec3::new(10.5, 42.0, 10.0), 0.0, 0.0, false, false, 0);

    // Build 2x3 Obsidian frame at origin (8, 42, 8), Axis::X
    let origin = IVec3::new(8, 42, 8);
    for h in 0..2 {
        for dy in 0..3 {
            client_a.send_block_change(
                origin.x + h,
                origin.y + dy,
                origin.z,
                BlockId::Air.to_u8(),
                0,
            );
        }
    }
    for h in -1..=2 {
        client_a.send_block_change(origin.x + h, origin.y - 1, origin.z, BlockId::Obsidian.to_u8(), 0);
        client_a.send_block_change(origin.x + h, origin.y + 3, origin.z, BlockId::Obsidian.to_u8(), 0);
    }
    for dy in 0..3 {
        client_a.send_block_change(origin.x - 1, origin.y + dy, origin.z, BlockId::Obsidian.to_u8(), 0);
        client_a.send_block_change(origin.x + 2, origin.y + dy, origin.z, BlockId::Obsidian.to_u8(), 0);
    }

    thread::sleep(Duration::from_millis(120));
    client_a.update(0.05);
    client_b.update(0.05);

    client_a.send_portal_ignite(0, origin);

    let deadline = Instant::now() + Duration::from_secs(4);
    let mut a_portal_id = None;
    let mut b_portal_id = None;
    let mut a_rether_chunk = false;
    let mut b_rether_chunk = false;
    while Instant::now() < deadline
        && (a_portal_id.is_none() || b_portal_id.is_none() || !a_rether_chunk || !b_rether_chunk)
    {
        for ev in client_a.update(0.05) {
            match ev {
                NetworkEvent::PortalAdded { portal } => a_portal_id = Some(portal.id),
                NetworkEvent::ChunkData { dimension: 1, .. } => a_rether_chunk = true,
                _ => {}
            }
        }
        for ev in client_b.update(0.05) {
            match ev {
                NetworkEvent::PortalAdded { portal } => b_portal_id = Some(portal.id),
                NetworkEvent::ChunkData { dimension: 1, .. } => b_rether_chunk = true,
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    let portal_id = a_portal_id.expect("Client A should receive PortalAdded");
    assert_eq!(b_portal_id, Some(portal_id), "Client B should receive the same PortalAdded ID");
    assert!(a_rether_chunk && b_rether_chunk, "nearby clients should receive pre-streamed Rether chunks");

    let mut client_c = NetworkClient::connect(&format!("127.0.0.1:{}", server.port), "PortalC").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut c_synced = false;
    while Instant::now() < deadline && !c_synced {
        client_a.update(0.05);
        client_b.update(0.05);
        for ev in client_c.update(0.05) {
            if let NetworkEvent::PortalSync { portals } = ev {
                c_synced = portals.iter().any(|p| p.id == portal_id);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(c_synced, "late joiner Client C should receive PortalSync with active portal");

    // Break one Obsidian frame block; all clients must receive PortalRemoved.
    client_a.send_block_change(origin.x, origin.y - 1, origin.z, BlockId::Air.to_u8(), 0);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut a_removed = false;
    let mut b_removed = false;
    let mut c_removed = false;
    while Instant::now() < deadline && !(a_removed && b_removed && c_removed) {
        for ev in client_a.update(0.05) {
            if matches!(ev, NetworkEvent::PortalRemoved { portal_id: pid } if pid == portal_id) {
                a_removed = true;
            }
        }
        for ev in client_b.update(0.05) {
            if matches!(ev, NetworkEvent::PortalRemoved { portal_id: pid } if pid == portal_id) {
                b_removed = true;
            }
        }
        for ev in client_c.update(0.05) {
            if matches!(ev, NetworkEvent::PortalRemoved { portal_id: pid } if pid == portal_id) {
                c_removed = true;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(a_removed && b_removed && c_removed, "all clients should receive PortalRemoved");

    client_a.disconnect();
    client_b.disconnect();
    client_c.disconnect();
    drop(server);
}
