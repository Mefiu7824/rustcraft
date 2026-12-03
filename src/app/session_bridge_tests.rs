//! Testy integracyjne fasady `session_bridge` (`LocalServerSession` <-> `RustCraftApp`).

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::player::{GameMode, ItemStack};
use crate::features::world::{DimensionId, World, WorldGeneratorType};

use super::{ActiveSessionMode, AppOutput, RustCraftApp};

#[test]
fn enter_local_server_world_switches_mode_to_local_and_streams_spawn_chunks() {
    let mut app = RustCraftApp::new(320, 180, "software", 777);
    assert_eq!(app.active_session_mode(), ActiveSessionMode::None);
    let world = World::new_with_generator(777, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    app.enter_local_server_world(world, pos);
    assert_eq!(app.active_session_mode(), ActiveSessionMode::Local);
    assert!(app.has_server_session());
    assert!(app.world.is_remote_world);
    assert!(!app.world.chunks.is_empty());
}

#[test]
fn local_crafting_syncs_result_to_cursor() {
    let mut app = RustCraftApp::new(320, 180, "software", 780);
    let world = World::new_with_generator(780, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    app.enter_local_server_world(world, pos);
    app.local_session
        .as_mut()
        .unwrap()
        .core
        .players
        .get_mut(&1)
        .unwrap()
        .inventory
        .add_item(BlockId::Wood, 1);
    let pattern = [BlockId::Wood.to_u8(), 0, 0, 0];

    app.send_session_craft_recipe(2, &pattern, 1, true);
    let events = app.local_session.as_mut().unwrap().drain_pending();
    app.apply_local_session_events(events, &mut AppOutput::default());

    assert_eq!(
        app.player.inventory.held_item,
        Some(ItemStack::new(BlockId::Planks, 4))
    );
}

#[test]
fn chest_open_edit_close_reopen_preserves_items_survival_and_creative() {
    let mut app = RustCraftApp::new(320, 180, "software", 778);
    let world = World::new_with_generator(778, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    app.enter_local_server_world(world, pos);

    let chest_pos = IVec3::new(8, 4, 8);
    {
        let sess = app.local_session.as_mut().unwrap();
        sess.core
            .world
            .ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        sess.core
            .world
            .set_block(DimensionId::Overworld, chest_pos, BlockId::Chest);
        let p = sess.core.players.get_mut(&1).unwrap();
        p.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Diamond, 5));
        sess.core
            .mark_player_dirty(1, crate::features::server::PlayerDirty::INVENTORY);
    }
    let mut out = AppOutput::default();
    let ev = app.local_session.as_mut().unwrap().tick(0.05);
    app.apply_local_session_events(ev, &mut out);

    app.waiting_initial_container_sync = Some((0, chest_pos));
    app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
    let ev = app.local_session.as_mut().unwrap().drain_pending();
    app.apply_local_session_events(ev, &mut out);
    assert!(app.waiting_initial_container_sync.is_none());

    app.world.get_or_create_chest(chest_pos).items[0] = Some(ItemStack::new(BlockId::Diamond, 5));
    app.player.inventory.hotbar[0] = None;
    app.container_dirty = true;
    app.finalize_container_close(1, chest_pos, &mut out);
    let ev = app.local_session.as_mut().unwrap().tick(0.05);
    app.apply_local_session_events(ev, &mut out);

    app.world.chests.clear();
    app.player.gamemode = GameMode::Creative;
    app.local_session
        .as_mut()
        .unwrap()
        .core
        .players
        .get_mut(&1)
        .unwrap()
        .gamemode = 1;
    app.waiting_initial_container_sync = Some((0, chest_pos));
    app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
    let ev = app.local_session.as_mut().unwrap().drain_pending();
    app.apply_local_session_events(ev, &mut out);
    assert_eq!(
        app.world.chests[&chest_pos].items[0],
        Some(ItemStack::new(BlockId::Diamond, 5))
    );
    app.container_dirty = false;
    app.finalize_container_close(1, chest_pos, &mut out);
    let ev = app.local_session.as_mut().unwrap().tick(0.05);
    app.apply_local_session_events(ev, &mut out);
    assert_eq!(
        app.local_session.as_ref().unwrap().core.sim.chests[&(DimensionId::Overworld, chest_pos)]
            .items[0],
        Some(ItemStack::new(BlockId::Diamond, 5))
    );
}

#[test]
fn chest_close_with_full_inventory_returns_or_drops_cursor_item() {
    let mut app = RustCraftApp::new(320, 180, "software", 779);
    let world = World::new_with_generator(779, WorldGeneratorType::Superflat);
    let pos = world.player_position;
    app.enter_local_server_world(world, pos);

    let chest_pos = IVec3::new(8, 4, 8);
    {
        let sess = app.local_session.as_mut().unwrap();
        sess.core
            .world
            .ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        sess.core
            .world
            .set_block(DimensionId::Overworld, chest_pos, BlockId::Chest);
        let mut full_chest = crate::features::world::ChestData::new();
        for s in &mut full_chest.items {
            *s = Some(ItemStack::new(BlockId::Dirt, 64));
        }
        sess.core
            .sim
            .chests
            .insert((DimensionId::Overworld, chest_pos), full_chest);
        let p = sess.core.players.get_mut(&1).unwrap();
        for s in &mut p.inventory.hotbar {
            *s = Some(ItemStack::new(BlockId::Stone, 64));
        }
        for s in &mut p.inventory.main {
            *s = Some(ItemStack::new(BlockId::Cobblestone, 64));
        }
        p.cursor_item = Some(ItemStack::new(BlockId::GoldIngot, 3));
    }
    let mut out = AppOutput::default();
    app.waiting_initial_container_sync = Some((0, chest_pos));
    app.send_session_interact_block(0, chest_pos.x, chest_pos.y, chest_pos.z);
    let ev = app.local_session.as_mut().unwrap().drain_pending();
    app.apply_local_session_events(ev, &mut out);
    for s in &mut app.player.inventory.hotbar {
        *s = Some(ItemStack::new(BlockId::Stone, 64));
    }
    for s in &mut app.player.inventory.main {
        *s = Some(ItemStack::new(BlockId::Cobblestone, 64));
    }
    app.player.inventory.held_item = Some(ItemStack::new(BlockId::GoldIngot, 3));

    app.finalize_container_close(1, chest_pos, &mut out);
    assert!(app.player.inventory.held_item.is_none());
    let ev = app.local_session.as_mut().unwrap().tick(0.05);
    app.apply_local_session_events(ev, &mut out);
    assert!(app
        .items
        .iter()
        .any(|it| it.block == BlockId::GoldIngot && it.count == 3));
}
