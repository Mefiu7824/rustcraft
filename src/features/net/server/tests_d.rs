use std::thread;
use std::time::{Duration, Instant};

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::client::{NetworkClient, NetworkEvent};
use crate::features::net::protocol::{ChestSnapshot, InventorySnapshot};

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
            ..Default::default()
        },
    )
    .unwrap();

    let mut client_a = connect_and_wait_chunk(server.port, "PortalA");
    let mut client_b = connect_and_wait_chunk(server.port, "PortalB");

    client_a.send_position(Vec3::new(8.5, 42.0, 10.0), 0.0, 0.0, false, false, false, 0);
    client_b.send_position(Vec3::new(10.5, 42.0, 10.0), 0.0, 0.0, false, false, false, 0);
    client_a.send_chat("/gamemode creative");
    thread::sleep(Duration::from_millis(80));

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

#[test]
fn player_death_hides_from_pvp_syncs_to_late_joiner_and_respawns_at_spawn() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 42.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();

    let mut client_a = connect_and_wait_chunk(server.port, "DeadA");
    let mut client_b = connect_and_wait_chunk(server.port, "AliveB");
    let a_id = client_a.local_id.expect("Client A local_id");

    let death_pos = Vec3::new(12.5, 42.0, 12.5);
    client_a.send_position(death_pos, 0.0, 0.0, false, false, false, 0);
    client_b.send_position(Vec3::new(12.5, 42.0, 13.0), 0.0, 0.0, false, false, false, 0);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline
        && client_b
            .remote_players
            .get(&a_id)
            .is_none_or(|rp| (rp.target_pos - death_pos).length() > 0.2)
    {
        client_a.update(0.05);
        client_b.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client_b.remote_players.contains_key(&a_id),
        "Client B must see Client A before death"
    );

    client_a.send_chat("/kill");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut b_saw_just_died = false;
    while Instant::now() < deadline && !b_saw_just_died {
        client_a.update(0.05);
        for ev in client_b.update(0.05) {
            if let NetworkEvent::PlayerState {
                player_id,
                is_dead: true,
                just_died: true,
                ..
            } = ev
            {
                if player_id == a_id {
                    b_saw_just_died = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(b_saw_just_died, "Client B should see just_died PlayerState for A");
    assert!(client_b.remote_players[&a_id].is_dead);

    // Dead player cannot be PvP-damaged and cannot place/break blocks.
    client_b.send_attack_player(a_id, 5.0);
    client_a.send_block_change(12, 40, 12, BlockId::Dirt.to_u8(), 0);
    client_a.send_chat("/gamemode creative");
    thread::sleep(Duration::from_millis(120));
    for ev in client_a.update(0.05) {
        assert!(
            !matches!(ev, NetworkEvent::PlayerHurt { .. })
                && !matches!(ev, NetworkEvent::BlockChanged { x: 12, y: 40, z: 12, .. }),
            "dead player must ignore PvP hurt and block changes"
        );
    }
    for ev in client_b.update(0.05) {
        assert!(!matches!(ev, NetworkEvent::PlayerHurt { .. }));
    }

    // Late joiner C sees A as is_dead.
    let mut client_c = connect_and_wait_chunk(server.port, "LateC");
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline
        && !client_c
            .remote_players
            .get(&a_id)
            .is_some_and(|rp| rp.is_dead)
    {
        client_a.update(0.05);
        client_b.update(0.05);
        client_c.update(0.05);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        client_c
            .remote_players
            .get(&a_id)
            .is_some_and(|rp| rp.is_dead),
        "late joiner C must receive A's dead state"
    );

    // Respawn brings A back to spawn (Overworld) and clears is_dead on B and C.
    client_a.send_player_respawn();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut a_teleported = None;
    let mut b_revived = false;
    let mut c_revived = false;
    while Instant::now() < deadline && (a_teleported.is_none() || !b_revived || !c_revived) {
        for ev in client_a.update(0.05) {
            if let NetworkEvent::Teleport { x, y, z, dimension, .. } = ev {
                a_teleported = Some((x, y, z, dimension));
            }
        }
        for ev in client_b.update(0.05) {
            if matches!(
                ev,
                NetworkEvent::PlayerState {
                    player_id,
                    is_dead: false,
                    dimension: 0,
                    ..
                } if player_id == a_id
            ) {
                b_revived = true;
            }
        }
        for ev in client_c.update(0.05) {
            if matches!(
                ev,
                NetworkEvent::PlayerState {
                    player_id,
                    is_dead: false,
                    dimension: 0,
                    ..
                } if player_id == a_id
            ) {
                c_revived = true;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(a_teleported, Some((8.5, 42.0, 8.5, 0)));
    assert!(b_revived && c_revived);
    assert!(!client_b.remote_players[&a_id].is_dead);
    assert!(!client_c.remote_players[&a_id].is_dead);

    client_a.disconnect();
    client_b.disconnect();
    client_c.disconnect();
    drop(server);
}

#[test]
fn authoritative_arrows_items_and_mobs_sync_without_mob_authority() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 54.0, 8.5),
            blocks: vec![
                (8, 53, 8, BlockId::Stone.to_u8()),
                (11, 56, 8, BlockId::Stone.to_u8()),
            ],
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .unwrap();

    let mut alice = connect_and_wait_chunk(server.port, "Alice");
    let mut bob = connect_and_wait_chunk(server.port, "Bob");
    alice.send_position(Vec3::new(8.5, 54.0, 8.5), 0.0, 0.0, false, false, false, 0);
    alice.send_chat("/gamemode creative");
    bob.send_position(Vec3::new(8.5, 54.0, 8.5), 0.0, 0.0, false, false, false, 0);
    thread::sleep(Duration::from_millis(80));
    alice.update(0.05);
    bob.update(0.05);

    alice.send_shoot_arrow(0, Vec3::new(9.5, 56.5, 8.5), Vec3::new(14.0, 0.2, 0.0), 6.0);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut arrow_id = None;
    while Instant::now() < deadline && arrow_id.is_none() {
        alice.update(0.05);
        for ev in bob.update(0.05) {
            if let NetworkEvent::ArrowSync { arrows } = ev {
                if let Some(a) = arrows.into_iter().find(|a| a.in_ground) {
                    arrow_id = Some(a.id);
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    let arrow_id = arrow_id.expect("Bob should observe Alice's arrow stuck in stone block");

    alice.send_block_change(11, 56, 8, BlockId::Air.to_u8(), 0);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_unstuck = false;
    while Instant::now() < deadline && !saw_unstuck {
        alice.update(0.05);
        for ev in bob.update(0.05) {
            if let NetworkEvent::ArrowSync { arrows } = ev {
                saw_unstuck |= arrows.into_iter().any(|a| a.id == arrow_id && !a.in_ground);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(saw_unstuck, "mining supporting stone should unstick arrow across clients");

    alice.send_drop_item(0, Vec3::new(8.5, 54.2, 8.5), Vec3::zero(), BlockId::GoldOre.to_u8(), 1);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut item_id = None;
    while Instant::now() < deadline && item_id.is_none() {
        alice.update(0.05);
        for ev in bob.update(0.05) {
            if let NetworkEvent::ItemSync { items } = ev {
                if let Some(it) = items
                    .into_iter()
                    .find(|i| i.block == BlockId::GoldOre.to_u8() && i.pickup_delay <= 0.0)
                {
                    item_id = Some(it.id);
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    let item_id = item_id.expect("dropped GoldOre should become pickable in ItemSync");

    bob.send_pickup_item(item_id);
    alice.send_pickup_item(item_id);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut total_grants = 0usize;
    while Instant::now() < deadline && total_grants == 0 {
        for ev in bob.update(0.05).into_iter().chain(alice.update(0.05)) {
            if matches!(
                ev,
                NetworkEvent::InventorySync { inv, .. }
                    if inv.hotbar.iter().flatten().any(|s| s.block == BlockId::GoldOre.to_u8() && s.count >= 1)
            ) {
                total_grants += 1;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(120));
    for ev in bob.update(0.05).into_iter().chain(alice.update(0.05)) {
        if matches!(
            ev,
            NetworkEvent::InventorySync { inv, .. }
                if inv.hotbar.iter().flatten().any(|s| s.block == BlockId::GoldOre.to_u8() && s.count >= 1)
        ) {
            total_grants += 1;
        }
    }
    assert_eq!(total_grants, 1, "atomic item pickup must grant GoldOre to exactly one client");

    alice.disconnect();
    bob.disconnect();
    drop(server);
}

#[test]
fn full_e2e_movement_chest_persistence_and_fluid_sync() {
    let world_dir = std::env::temp_dir().join(format!("rustcraft_e2e_p7_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&world_dir);

    let mut blocks = Vec::new();
    for x in 4..=14 {
        for z in 4..=14 {
            for y in 54..=60 {
                blocks.push((x, y, z, BlockId::Air.to_u8()));
            }
            blocks.push((x, 53, z, BlockId::Stone.to_u8()));
        }
    }
    for x in 9..=13 {
        blocks.push((x, 55, 12, BlockId::Stone.to_u8()));
    }
    blocks.push((8, 54, 10, BlockId::Chest.to_u8()));

    let state = EmbeddedServerState {
        seed: 778899,
        time_of_day: 200.0,
        spawn_pos: (8.5, 55.62, 8.5),
        blocks,
        mobs: Vec::new(),
        world_dir: Some(world_dir.clone()),
        ..Default::default()
    };

    let nick = format!("E2E_{}", std::process::id());
    let player_dat = std::path::PathBuf::from("playerdata").join(format!("{nick}.dat"));
    let _ = std::fs::remove_file(&player_dat);

    let server = EmbeddedServer::start(0, state.clone()).unwrap();
    let mut client = connect_and_wait_chunk(server.port, &nick);
    thread::sleep(Duration::from_millis(100));
    let _ = client.update(0.05);

    // 1. Sprint-jump + crouch + fall over clear ground without rubber-band teleports
    let mut teleports = 0usize;
    let steps: &[(f32, f32, f32, bool, bool)] = &[
        (8.5, 55.62, 8.5, false, false),
        (8.85, 56.04, 8.5, false, true),
        (9.35, 56.77, 8.5, false, true),
        (9.85, 56.87, 8.5, false, true),
        (10.35, 56.27, 8.5, false, true),
        (10.70, 55.62, 8.5, false, false),
        (10.85, 55.27, 8.5, true, false),
        (10.50, 55.27, 8.5, true, false),
        (9.50, 55.62, 8.5, false, false),
        (8.50, 55.62, 8.5, false, false),
    ];
    for &(x, y, z, crouch, sprint) in steps {
        client.send_position(Vec3::new(x, y, z), 0.0, 0.0, crouch, sprint, false, 0);
        thread::sleep(Duration::from_millis(55));
        for ev in client.update(0.05) {
            if matches!(ev, NetworkEvent::Teleport { .. }) {
                teleports += 1;
            }
        }
    }
    assert_eq!(teleports, 0, "valid sprint-jump, crouch, and fall must not rubber-band");

    // 2. Obtain pickaxe + stones (respecting 750ms server chat cooldown), damage pickaxe by mining stone, move into chest, close & reopen
    client.send_chat(&format!("/give {nick} pickaxe 1"));
    thread::sleep(Duration::from_millis(820));
    client.send_chat(&format!("/give {nick} stone 5"));
    let mut latest_inv: Option<(u32, InventorySnapshot)> = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        for ev in client.update(0.05) {
            if let NetworkEvent::InventorySync { rev, inv } = ev {
                latest_inv = Some((rev, inv));
            }
        }
        if latest_inv.as_ref().is_some_and(|(_, inv)| {
            inv.hotbar.iter().flatten().any(|s| s.block == BlockId::IronPickaxe.to_u8())
                && inv.hotbar.iter().flatten().any(|s| s.block == BlockId::Stone.to_u8() && s.count == 5)
        }) {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    let (_, inv_given) = latest_inv.take().expect("client should receive /give items");
    assert!(
        inv_given.hotbar.iter().flatten().any(|s| s.block == BlockId::Stone.to_u8() && s.count == 5),
        "hotbar must have 5 stone from /give"
    );
    let pick_slot = inv_given
        .hotbar
        .iter()
        .position(|s| s.is_some_and(|st| st.block == BlockId::IronPickaxe.to_u8()))
        .expect("pickaxe in hotbar");
    client.send_select_hotbar_slot(pick_slot as u8);
    thread::sleep(Duration::from_millis(80));
    client.send_start_mining(0, 9, 53, 8);
    thread::sleep(Duration::from_millis(450));
    client.send_block_change(9, 53, 8, BlockId::Air.to_u8(), 0);

    let max_dur = BlockId::IronPickaxe.max_durability();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        for ev in client.update(0.05) {
            if let NetworkEvent::InventorySync { rev, inv } = ev {
                latest_inv = Some((rev, inv));
            }
        }
        if latest_inv.as_ref().is_some_and(|(_, inv)| {
            inv.hotbar[pick_slot].is_some_and(|s| s.durability > 0 && s.durability < max_dur)
        }) {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    let (inv_rev, mut moved_inv) = latest_inv.expect("mining stone should damage pickaxe");
    let damaged_pick = moved_inv.hotbar[pick_slot].take().unwrap();
    assert!(damaged_pick.durability > 0 && damaged_pick.durability < max_dur);
    let stone_slot = moved_inv
        .hotbar
        .iter()
        .position(|s| s.is_some_and(|st| st.block == BlockId::Stone.to_u8()))
        .expect("stone stack in hotbar");
    let stone_stack = moved_inv.hotbar[stone_slot].take().unwrap();

    client.send_interact_block(0, 8, 54, 10);
    let mut chest_rev_and_snap: Option<(u32, ChestSnapshot)> = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && chest_rev_and_snap.is_none() {
        for ev in client.update(0.05) {
            if let NetworkEvent::ContainerSync { rev, chest: Some(chest), x: 8, y: 54, z: 10, .. } = ev {
                chest_rev_and_snap = Some((rev, chest));
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    let (chest_rev, mut chest_snap) = chest_rev_and_snap.expect("opening chest must sync ContainerSync");
    chest_snap.items[0] = Some(damaged_pick);
    chest_snap.items[1] = Some(stone_stack);
    client.send_container_action(chest_rev, inv_rev, 0, 1, 8, 54, 10, moved_inv, Some(chest_snap), None);
    thread::sleep(Duration::from_millis(120));
    let _ = client.update(0.05);

    // Reopen chest before restart
    client.send_interact_block(0, 8, 54, 10);
    let mut reopened = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && reopened.is_none() {
        for ev in client.update(0.05) {
            if let NetworkEvent::ContainerSync { chest: Some(chest), x: 8, y: 54, z: 10, .. } = ev {
                reopened = Some(chest);
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    let reopened = reopened.expect("reopening chest must return synced items");
    assert_eq!(reopened.items[0], Some(damaged_pick));
    assert_eq!(reopened.items[1], Some(stone_stack));

    // 3. Restart server on same world_dir and verify chest items + durability persist
    client.disconnect();
    drop(server);
    let server2 = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            blocks: Vec::new(),
            ..state
        },
    )
    .unwrap();
    let mut client2 = connect_and_wait_chunk(server2.port, &nick);
    client2.send_position(Vec3::new(8.5, 55.62, 8.5), 0.0, 0.0, false, false, false, 0);
    thread::sleep(Duration::from_millis(80));
    client2.send_interact_block(0, 8, 54, 10);
    let mut persisted = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && persisted.is_none() {
        for ev in client2.update(0.05) {
            if let NetworkEvent::ContainerSync { chest: Some(chest), x: 8, y: 54, z: 10, .. } = ev {
                persisted = Some(chest);
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    let persisted = persisted.expect("restarted server must load persisted chest contents");
    assert_eq!(persisted.items[0], Some(damaged_pick));
    assert_eq!(persisted.items[1], Some(stone_stack));

    // 4. Water placement syncs meta < 8 flow levels and drains when source is removed
    client2.send_chat("/gamemode creative");
    thread::sleep(Duration::from_millis(80));
    client2.send_block_change(10, 56, 12, BlockId::Water.to_u8(), 0);
    let mut saw_flowing = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline && !saw_flowing {
        for ev in client2.update(0.05) {
            if let NetworkEvent::BlockChanged { x: 11, y: 56, z: 12, block, meta, dimension: 0 } = ev {
                if block == BlockId::Water.to_u8() && meta != 0 && (meta & 0x0F) < 8 {
                    saw_flowing = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(saw_flowing, "water spread must replicate non-source fluid meta < 8 over TCP");

    client2.send_block_change(10, 56, 12, BlockId::Air.to_u8(), 0);
    let mut saw_drained = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline && !saw_drained {
        for ev in client2.update(0.05) {
            if let NetworkEvent::BlockChanged { x: 11, y: 56, z: 12, block, dimension: 0, .. } = ev {
                if block == BlockId::Air.to_u8() {
                    saw_drained = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(saw_drained, "removing water source must drain flowing blocks over TCP");

    client2.disconnect();
    drop(server2);
    let _ = std::fs::remove_dir_all(&world_dir);
    let _ = std::fs::remove_file(&player_dat);
}

#[test]
fn rapid_start_mining_coalesces_on_client_and_never_kicks() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 56.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .expect("embedded server should start");
    let mut client = connect_and_wait_chunk(server.port, "Spinner");

    for i in 0..60 {
        client.send_start_mining(0, i, 55, 8);
    }
    assert_eq!(client.last_sent_mining_target, Some((0, 0, 55, 8)));
    assert_eq!(client.pending_mining_state, Some(Some((0, 59, 55, 8))));

    thread::sleep(Duration::from_millis(60));
    let _ = client.update(0.05);
    assert_eq!(client.last_sent_mining_target, Some((0, 59, 55, 8)));
    assert_eq!(client.pending_mining_state, None);
    assert!(client.is_connected, "coalesced mining bursts must never trigger disconnect");

    client.disconnect();
}

#[test]
fn rapid_disconnect_reconnect_clears_and_resets_observer_remote_player() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 56.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .expect("embedded server should start");

    let mut observer = connect_and_wait_chunk(server.port, "Observer7");
    let mut mover = connect_and_wait_chunk(server.port, "Mover7");
    let mover_id1 = mover.local_id.unwrap();

    // Move mover away from spawn and let observer observe it
    for step in 1..=5 {
        mover.send_position(
            Vec3::new(8.5 + step as f32 * 0.4, 56.0, 8.5),
            0.0,
            0.0,
            false,
            false,
            false,
            0,
        );
        thread::sleep(Duration::from_millis(55));
        let _ = observer.update(0.05);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = observer.update(0.05);
        if observer
            .remote_players
            .get(&mover_id1)
            .is_some_and(|rp| rp.pos.x > 10.0)
        {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(observer.remote_players.contains_key(&mover_id1));

    // Disconnect and wait for observer to clear old RemotePlayer
    mover.disconnect();
    drop(mover);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && observer.remote_players.contains_key(&mover_id1) {
        let _ = observer.update(0.05);
        thread::sleep(Duration::from_millis(15));
    }
    assert!(!observer.remote_players.contains_key(&mover_id1));

    // Reconnect and verify observer snaps directly to the reconnected player's position
    let mut mover2 = connect_and_wait_chunk(server.port, "Mover7");
    let mover_id2 = mover2.local_id.unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let _ = observer.update(0.01);
        if observer
            .remote_players
            .get(&mover_id2)
            .is_some_and(|rp| rp.has_initial_pos)
        {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    let rp2 = observer
        .remote_players
        .get(&mover_id2)
        .expect("observer must track reconnected player");
    assert!(rp2.has_initial_pos);
    assert!((rp2.pos - rp2.target_pos).length() < 0.01);

    mover2.disconnect();
    observer.disconnect();
}

#[test]
fn breaking_block_resets_mining_target_for_immediate_next_start_mining() {
    let server = EmbeddedServer::start(
        0,
        EmbeddedServerState {
            seed: 133742,
            time_of_day: 120.0,
            spawn_pos: (8.5, 56.0, 8.5),
            blocks: Vec::new(),
            mobs: Vec::new(),
            ..Default::default()
        },
    )
    .expect("embedded server should start");
    let mut client = connect_and_wait_chunk(server.port, "FastDigger");

    client.send_start_mining(0, 9, 55, 8);
    assert_eq!(client.last_sent_mining_target, Some((0, 9, 55, 8)));

    // Breaking a block immediately clears mining cooldown state so the next StartMining
    // (on the adjacent block or re-mined position) dispatches without 50ms coalescing delay.
    client.send_block_change(9, 55, 8, BlockId::Air.to_u8(), 0);
    assert_eq!(client.last_sent_mining_target, None);
    assert_eq!(client.pending_mining_state, None);

    client.send_start_mining(0, 10, 55, 8);
    assert_eq!(client.last_sent_mining_target, Some((0, 10, 55, 8)));
    assert_eq!(client.pending_mining_state, None);

    client.disconnect();
}
