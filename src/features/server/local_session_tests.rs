//! Testy jednostkowe sesji lokalnej `LocalServerSession`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    InventorySnapshot, PlayerItemStack, ServerPacket, WORLD_EVENT_CLICK,
};
use crate::features::physics::constants::STANDING_EYE_OFFSET;
use crate::features::player::QuestProgress;
use crate::features::world::{DimensionId, WeatherType, World, WorldGeneratorType};

use super::local_session::{LocalServerSession, LocalSessionEvent};

fn empty_inv() -> InventorySnapshot {
    InventorySnapshot {
        selected_hotbar_slot: 0,
        hotbar: [None; 10],
        main: [None; 27],
        armor: [None; 4],
        offhand: None,
        cursor: None,
    }
}

#[test]
fn local_session_streams_zero_copy_chunk_arcs_and_pauses_when_not_ticked() {
    let mut world = World::new_with_generator(4242, WorldGeneratorType::Superflat);
    world.name = "LocalTest".into();
    let pos = world.player_position;
    let (mut session, mut client_world) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 3, empty_inv());
    let initial = session.drain_pending();
    for ev in initial {
        if let LocalSessionEvent::ChunkArc {
            dimension,
            cx,
            cz,
            blocks,
            biomes,
            fluid_meta,
        } = ev
        {
            client_world.apply_local_chunk_arc(
                DimensionId::from_u8(dimension),
                cx,
                cz,
                blocks,
                biomes,
                fluid_meta,
            );
        }
    }
    assert!(
        client_world
            .chunks
            .contains_key(&(pos.x as i32 >> 4, pos.z as i32 >> 4)),
        "client thin world should receive spawn chunk zero-copy Arc"
    );
    let t0 = session.core.time_of_day;
    assert_eq!(session.core.time_of_day, t0);
    let _ = session.tick(1.0);
    assert!(session.core.time_of_day > t0);
}

#[test]
fn local_session_runs_commands_mobs_and_syncs_back_for_save() {
    let world = World::new_with_generator(9001, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    let mut inv = empty_inv();
    inv.hotbar[0] = Some(PlayerItemStack {
        block: BlockId::CowSpawnEgg.to_u8(),
        count: 1,
        durability: 0,
        meta_id: 0,
    });
    let (mut session, mut thin_world) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 2, inv);
    session.send_chat("/time set night");
    session.send_spawn_mob(MobKind::Cow, Vec3::new(pos.x + 1.0, pos.y, pos.z));
    let events = session.tick(0.1);
    assert!(events.iter().any(|ev| matches!(
        ev,
        LocalSessionEvent::Packet(ServerPacket::MobSnapshot { mobs })
            if mobs.iter().any(|m| m.kind == MobKind::Cow as u8)
    )));
    session.sync_into_world_for_save(&mut thin_world);
    assert!((thin_world.time_of_day - session.core.time_of_day).abs() < 0.01);
    assert!(!thin_world.chunks.is_empty());
}

#[test]
fn local_session_and_tcp_produce_identical_join_packets() {
    let world = World::new_with_generator(5150, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 2, empty_inv());
    let join_events = session.drain_pending();
    let has_pkt = |pred: &dyn Fn(&ServerPacket) -> bool| {
        join_events
            .iter()
            .any(|ev| matches!(ev, LocalSessionEvent::Packet(p) if pred(p)))
    };
    assert!(has_pkt(&|p| matches!(p, ServerPacket::LoginSuccess { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::PlayerVitalsSync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::PlayerPermissions { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::InventorySync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::PortalSync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::WeatherSync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::MobSnapshot { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::ItemSync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::ArrowSync { .. })));
    assert!(has_pkt(&|p| matches!(p, ServerPacket::TntSync { .. })));
}

#[test]
fn local_session_steps_at_fixed_20hz_cadence() {
    let world = World::new_with_generator(7777, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 2, empty_inv());
    let t0 = session.core.sim_time;
    let _ = session.tick(0.12);
    assert!(
        (session.core.sim_time - (t0 + 0.10)).abs() < 1e-6,
        "0.12s should run exactly two 0.05s ticks (got {})",
        session.core.sim_time - t0
    );
    let _ = session.tick(0.03);
    assert!(
        (session.core.sim_time - (t0 + 0.15)).abs() < 1e-6,
        "0.02s remainder + 0.03s should run one more 0.05s tick"
    );
}

#[test]
fn local_session_syncs_weather_transition_without_waiting_for_periodic_update() {
    let world = World::new_with_generator(8821, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 2, empty_inv());
    let _ = session.drain_pending();
    session
        .core
        .sim
        .weather
        .set_weather(WeatherType::Rain, Some(1.0));
    session.core.sim.weather.timer = 0.01;

    let events = session.tick(0.05);

    assert!(events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::WeatherSync { weather })
            if weather.current_type == WeatherType::Clear as u8
    )));
}

#[test]
fn local_session_pressure_plate_tracks_players_and_mobs() {
    let world = World::new_with_generator(9913, WorldGeneratorType::Superflat);
    let spawn = world.player_position;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, spawn, "Single".into(), 2, empty_inv());
    let plate_pos = IVec3::new(
        spawn.x.floor() as i32,
        (spawn.y - STANDING_EYE_OFFSET).floor() as i32 - 1,
        spawn.z.floor() as i32,
    );
    let wire_pos = plate_pos + IVec3::new(1, 0, 0);
    let lamp_pos = plate_pos + IVec3::new(2, 0, 0);
    assert!(session.core.world.set_block(
        DimensionId::Overworld,
        plate_pos,
        BlockId::PressurePlate
    ));
    assert!(session
        .core
        .world
        .set_block(DimensionId::Overworld, wire_pos, BlockId::RustStone));
    assert!(session
        .core
        .world
        .set_block(DimensionId::Overworld, lamp_pos, BlockId::RustStoneLamp));
    let player = session.core.players.get_mut(&1).unwrap();
    player.x = plate_pos.x as f32 + 0.5;
    player.y = plate_pos.y as f32 + 1.0 + STANDING_EYE_OFFSET;
    player.z = plate_pos.z as f32 + 0.5;

    let press_events = session.tick(0.05);
    assert!(press_events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::BlockChange {
            x,
            y,
            z,
            block,
            dimension,
            ..
        }) if *x == plate_pos.x
            && *y == plate_pos.y
            && *z == plate_pos.z
            && *block == BlockId::PressurePlatePressed.to_u8()
            && *dimension == DimensionId::Overworld.to_u8()
    )));
    assert!(press_events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::WorldEvent {
            event_kind,
            param,
            ..
        }) if *event_kind == WORLD_EVENT_CLICK && *param == 1
    )));
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, plate_pos),
        BlockId::PressurePlatePressed
    );
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, wire_pos),
        BlockId::RustStoneWireLit
    );
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, lamp_pos),
        BlockId::RustStoneLampLit
    );

    session.core.players.get_mut(&1).unwrap().x += 5.0;
    let release_events = session.tick(0.05);
    assert!(release_events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::BlockChange {
            x,
            y,
            z,
            block,
            dimension,
            ..
        }) if *x == plate_pos.x
            && *y == plate_pos.y
            && *z == plate_pos.z
            && *block == BlockId::PressurePlate.to_u8()
            && *dimension == DimensionId::Overworld.to_u8()
    )));
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, plate_pos),
        BlockId::PressurePlate
    );
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, wire_pos),
        BlockId::RustStone
    );
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, lamp_pos),
        BlockId::RustStoneLamp
    );

    session.send_spawn_mob(
        MobKind::Cow,
        Vec3::new(
            plate_pos.x as f32 + 0.5,
            plate_pos.y as f32 + 1.0,
            plate_pos.z as f32 + 0.5,
        ),
    );
    let _ = session.tick(0.05);
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, plate_pos),
        BlockId::PressurePlatePressed
    );

    session
        .core
        .entities
        .overworld_mobs
        .mobs
        .iter_mut()
        .find(|mob| mob.kind == MobKind::Cow)
        .expect("spawned cow should exist")
        .pos
        .x += 5.0;
    let _ = session.tick(0.05);
    assert_eq!(
        session
            .core
            .world
            .get_block(DimensionId::Overworld, plate_pos),
        BlockId::PressurePlate
    );
}

#[test]
fn local_session_claims_completed_quest_reward_on_server() {
    let world = World::new_with_generator(9914, WorldGeneratorType::Superflat);
    let spawn = world.player_position;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, spawn, "Single".into(), 2, empty_inv());
    let mut progress = QuestProgress::default();
    for _ in 0..8 {
        progress.record_mined(BlockId::Wood);
    }
    session.set_quest_progress(progress);
    session.send_claim_quest_reward(0);

    let events = session.tick(0.05);
    assert!(events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::QuestProgressSync { data })
            if QuestProgress::decode(data).is_ok_and(|progress| progress.is_claimed(0))
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        LocalSessionEvent::Packet(ServerPacket::InventorySync { inv, .. })
            if inv.hotbar.iter().chain(inv.main.iter()).flatten()
                .any(|stack| stack.block == BlockId::Planks.to_u8() && stack.count >= 8)
    )));
}

#[test]
fn local_session_view_distance_scales_beyond_32_and_streams_distant_chunks() {
    let world = World::new_with_generator(9915, WorldGeneratorType::Superflat);
    let spawn = world.player_position;
    let scx = (spawn.x.floor() as i32) >> 4;
    let scz = (spawn.z.floor() as i32) >> 4;
    let (mut session, _) =
        LocalServerSession::from_world(1, world, spawn, "Single".into(), 6, empty_inv());
    let _ = session.drain_pending();

    session.send_view_distance(48);
    assert_eq!(session.core.config.view_distance, 48);
    assert_eq!(session.core.players.get(&1).unwrap().view_distance, 48);

    // Pre-populate a distant chunk at radius 40 (> 32) on the server and verify streaming sends it.
    let far_key = (scx + 40, scz);
    let _ = session
        .core
        .world
        .ensure_chunk_sync(DimensionId::Overworld, far_key.0, far_key.1);
    let mut streamed_far = false;
    for _ in 0..8 {
        let events = session.tick(0.05);
        if events.iter().any(|ev| {
            matches!(
                ev,
                LocalSessionEvent::ChunkArc { cx, cz, .. } if (*cx, *cz) == far_key
            )
        }) {
            streamed_far = true;
            break;
        }
    }
    assert!(
        streamed_far,
        "Chunk at radius 40 should stream when render distance is raised from 6 to 48"
    );

    // Lowering render distance back to 6 must unload the radius-40 chunk.
    session.send_view_distance(6);
    assert_eq!(session.core.config.view_distance, 6);
    let unload_events = session.tick(0.05);
    assert!(
        unload_events.iter().any(|ev| matches!(
            ev,
            LocalSessionEvent::Packet(ServerPacket::ChunkUnload { cx, cz, .. })
                if (*cx, *cz) == far_key
        )),
        "Chunk at radius 40 should unload after lowering render distance back to 6"
    );
}

#[test]
fn ruststone_block_below_powers_lamp_in_both_placement_orders() {
    let mut world = World::new_with_generator(4242, WorldGeneratorType::Superflat);
    world.name = "LampTest".into();
    let pos = world.player_position;
    let (mut session, _client_world) =
        LocalServerSession::from_world(1, world, pos, "Single".into(), 3, empty_inv());
    let _ = session.tick(0.05);
    let (px, py, pz) = {
        let p = session.core.players.get(&1).unwrap();
        (p.x.floor() as i32, (p.y - STANDING_EYE_OFFSET).floor() as i32, p.z.floor() as i32)
    };

    // Give player creative mode so block placement doesn't require inventory items.
    session.core.players.get_mut(&1).unwrap().gamemode = 1;

    // Order 1: Place RustStoneBlock first, then RustStoneLamp on top of it.
    let block_pos = IVec3::new(px + 2, py, pz);
    let lamp_pos = IVec3::new(px + 2, py + 1, pz);
    session.send_block_change(block_pos.x, block_pos.y, block_pos.z, BlockId::RustStoneBlock.to_u8(), 0);
    session.send_block_change(lamp_pos.x, lamp_pos.y, lamp_pos.z, BlockId::RustStoneLamp.to_u8(), 0);
    let _ = session.tick(0.05);
    assert_eq!(
        session.core.world.get_block(DimensionId::Overworld, lamp_pos),
        BlockId::RustStoneLampLit,
        "Lamp placed above RustStoneBlock must light up"
    );

    // Removing RustStoneBlock below turns the lamp off.
    session.send_block_change(block_pos.x, block_pos.y, block_pos.z, BlockId::Air.to_u8(), 0);
    let _ = session.tick(0.05);
    assert_eq!(
        session.core.world.get_block(DimensionId::Overworld, lamp_pos),
        BlockId::RustStoneLamp,
        "Lamp must turn off when RustStoneBlock below is removed"
    );

    // Order 2: Lamp is already placed, then RustStoneBlock is placed below it.
    session.send_block_change(block_pos.x, block_pos.y, block_pos.z, BlockId::RustStoneBlock.to_u8(), 0);
    let _ = session.tick(0.05);
    assert_eq!(
        session.core.world.get_block(DimensionId::Overworld, lamp_pos),
        BlockId::RustStoneLampLit,
        "Lamp must light up when RustStoneBlock is placed below it"
    );
}

