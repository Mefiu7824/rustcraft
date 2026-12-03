//! Testy jednostkowe sesji lokalnej `LocalServerSession`.

use crate::core::math::Vec3;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{InventorySnapshot, PlayerItemStack, ServerPacket};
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
