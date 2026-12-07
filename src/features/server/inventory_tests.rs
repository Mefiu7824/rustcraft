//! Testy jednostkowe autorytatywnego ekwipunku, craftingu, kopania, stawiania i kontenerów (Faza 7).

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, PlayerData, PlayerItemStack, ServerPacket,
};
use crate::features::player::ItemStack;
use crate::features::world::DimensionId;

use super::{OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence};

fn test_core() -> ServerCore {
    let cfg = ServerCoreConfig {
        level_seed: 133742,
        motd: String::new(),
        max_players: 8,
        pvp: true,
        default_gamemode: 0,
        force_gamemode: false,
        op_permission_level: PermissionLevel::Owner,
        allow_spawn_command: false,
        difficulty: "normal".to_string(),
        view_distance: 4,
        spawn_pos: (8.5, 50.0, 8.5),
        level_name: "test".to_string(),
        auto_save_interval_secs: 60,
        skeleton_arrows_pickup: true,
        arrow_despawn_seconds: 30.0,
        ..ServerCoreConfig::default()
    };
    ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn net_item(block: BlockId, count: u8) -> Option<PlayerItemStack> {
    Some(PlayerItemStack {
        block: block.to_u8(),
        count,
        durability: block.max_durability(),
        meta_id: 0,
    })
}

fn empty_player_data() -> PlayerData {
    PlayerData {
        x: 8.5,
        y: 50.0,
        z: 8.5,
        health: 20.0,
        max_health: 20.0,
        hunger: 20.0,
        max_hunger: 20.0,
        saturation: 5.0,
        exhaustion: 0.0,
        air: 10.0,
        selected_hotbar_slot: 0,
        hotbar: [None; 10],
        main: [None; 27],
        armor: [None; 4],
        offhand: None,
        spawn_point: None,
        dimension: 0,
        gamemode: 0,
    }
}

#[test]
fn forged_player_data_layout_cannot_conjure_items_or_invalid_armor() {
    let mut core = test_core();
    core.add_player(1, "Spoofer".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Dirt, 1));
    core.drain_outgoing();

    let mut forged = empty_player_data();
    forged.hotbar[0] = net_item(BlockId::Diamond, 64);
    assert!(!core.apply_client_inventory_layout(1, &forged));
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Diamond), 0);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Dirt), 1);
    assert!(core
        .drain_outgoing()
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { .. }))));

    let mut armor_spoof = empty_player_data();
    armor_spoof.armor[0] = net_item(BlockId::Dirt, 1);
    assert!(!core.apply_client_inventory_layout(1, &armor_spoof));

    let mut valid_move = empty_player_data();
    valid_move.main[5] = net_item(BlockId::Dirt, 1);
    assert!(core.apply_client_inventory_layout(1, &valid_move));
    assert_eq!(core.players[&1].inventory.hotbar[0], None);
    assert_eq!(
        core.players[&1].inventory.main[5].map(|s| (s.block, s.count)),
        Some((BlockId::Dirt, 1))
    );
}

#[test]
fn container_action_enforces_item_conservation_and_furnace_output_lock() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(9, 50, 8), BlockId::Chest);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(10, 50, 8), BlockId::Furnace);
    core.add_player(1, "Mover".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Cobblestone, 2));
    core.drain_outgoing();

    let mut inv_after = core.player_inventory_snapshot(1).unwrap();
    inv_after.hotbar[0] = net_item(BlockId::Cobblestone, 1);
    let mut chest_items = [None; 27];
    chest_items[0] = net_item(BlockId::Cobblestone, 1);
    core.handle_container_action(
        1,
        0,
        0,
        0,
        1,
        9,
        50,
        8,
        inv_after.clone(),
        Some(ChestSnapshot {
            x: 9,
            y: 50,
            z: 8,
            items: chest_items,
        }),
        None,
    )
    .expect("valid chest move must pass conservation");

    let mut conjure_chest = chest_items;
    conjure_chest[1] = net_item(BlockId::Diamond, 64);
    assert!(core
        .handle_container_action(
            1,
            0,
            0,
            0,
            1,
            9,
            50,
            8,
            inv_after,
            Some(ChestSnapshot {
                x: 9,
                y: 50,
                z: 8,
                items: conjure_chest,
            }),
            None,
        )
        .is_err());
    assert_eq!(
        core.sim.chests[&(DimensionId::Overworld, IVec3::new(9, 50, 8))].items[1],
        None
    );

    let mut empty_inv: InventorySnapshot = core.player_inventory_snapshot(1).unwrap();
    empty_inv.hotbar[0] = None;
    assert!(core
        .handle_container_action(
            1,
            0,
            0,
            0,
            2,
            10,
            50,
            8,
            empty_inv,
            None,
            Some(FurnaceSnapshot {
                x: 10,
                y: 50,
                z: 8,
                input: None,
                fuel: None,
                output: net_item(BlockId::Cobblestone, 1),
                burn_time_remaining: 0.0,
                burn_time_total: 0.0,
                cook_progress: 0.0,
            }),
        )
        .is_err());
}

#[test]
fn survival_unowned_placement_instamine_and_craft_validation() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(9, 50, 8), BlockId::Air);
    core.world
        .set_block(DimensionId::Overworld, IVec3::new(10, 50, 8), BlockId::Obsidian);
    core.add_player(1, "Surv".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.drain_outgoing();

    // Nie można postawić bloku bez przedmiotu w ekwipunku.
    assert!(core
        .handle_block_change(1, 0, 9, 50, 8, BlockId::DiamondBlock.to_u8())
        .is_err());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(9, 50, 8)),
        BlockId::Air
    );
    let out = core.drain_outgoing();
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::BlockChange { x: 9, y: 50, z: 8, block, .. })
            if *block == BlockId::Air.to_u8()
    )));

    // 0 ms instamine Obsidianu odrzucone.
    core.handle_start_mining(1, 0, 10, 50, 8);
    assert!(core
        .handle_block_change(1, 0, 10, 50, 8, BlockId::Air.to_u8())
        .is_err());
    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(10, 50, 8)),
        BlockId::Obsidian
    );

    // Crafting bez składników odrzucony; z Wood -> Planks x4 po stronie serwera.
    let pat = [BlockId::Wood.to_u8(), 0, 0, 0];
    assert!(core.handle_craft_recipe(1, 2, &pat, 1, false).is_err());
    core.players
        .get_mut(&1)
        .unwrap()
        .inventory
        .add_item(BlockId::Wood, 1);
    core.handle_craft_recipe(1, 2, &pat, 1, false).unwrap();
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Wood), 0);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Planks), 4);
}

#[test]
fn tilling_damages_hoe_only_after_accepted_block_change() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in [9, 10] {
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(x, 50, 8), BlockId::Grass);
    }
    core.add_player(1, "Farmer".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::with_durability(BlockId::WoodenHoe, 1, 2));
    core.drain_outgoing();

    core.handle_block_change(1, 0, 9, 50, 8, BlockId::Farmland.to_u8())
        .unwrap();
    assert_eq!(
        core.players[&1].inventory.hotbar[0],
        Some(ItemStack::with_durability(BlockId::WoodenHoe, 1, 1))
    );
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { .. })
    )));

    core.handle_block_change(1, 0, 10, 50, 8, BlockId::Farmland.to_u8())
        .unwrap();
    assert_eq!(core.players[&1].inventory.hotbar[0], None);
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { .. })
    )));
}

#[test]
fn tnt_is_mined_with_left_click_and_ignited_with_flint_interaction() {
    let pos = IVec3::new(9, 50, 8);
    let mut mining_core = test_core();
    let _ = mining_core
        .world
        .ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    mining_core
        .world
        .set_block(DimensionId::Overworld, pos, BlockId::Tnt);
    mining_core.add_player(1, "Miner".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    mining_core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::with_durability(BlockId::FlintAndSteel, 1, 5));

    mining_core
        .handle_block_change(1, 0, pos.x, pos.y, pos.z, BlockId::Air.to_u8())
        .unwrap();
    assert_eq!(
        mining_core.world.get_block(DimensionId::Overworld, pos),
        BlockId::Air
    );
    assert_eq!(
        mining_core.players[&1].inventory.hotbar[0],
        Some(ItemStack::with_durability(BlockId::FlintAndSteel, 1, 5))
    );
    assert!(mining_core
        .entities
        .items
        .iter()
        .any(|item| item.block == BlockId::Tnt));
    assert!(mining_core.tnt_sync_entries().is_empty());

    let mut ignition_core = test_core();
    let _ = ignition_core
        .world
        .ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    ignition_core
        .world
        .set_block(DimensionId::Overworld, pos, BlockId::Tnt);
    ignition_core.add_player(1, "Igniter".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    ignition_core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::with_durability(BlockId::FlintAndSteel, 1, 5));

    ignition_core
        .handle_interact_block(1, 0, pos.x, pos.y, pos.z)
        .unwrap();
    assert!(ignition_core.entities.items.is_empty());
    assert_eq!(ignition_core.tnt_sync_entries().len(), 1);
    assert_eq!(
        ignition_core.players[&1].inventory.hotbar[0],
        Some(ItemStack::with_durability(BlockId::FlintAndSteel, 1, 4))
    );
}

#[test]
fn crafting_output_can_be_placed_on_authoritative_cursor() {
    let mut core = test_core();
    core.add_player(1, "Crafter".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players
        .get_mut(&1)
        .unwrap()
        .inventory
        .add_item(BlockId::Wood, 1);
    let pattern = [BlockId::Wood.to_u8(), 0, 0, 0];

    core.handle_craft_recipe(1, 2, &pattern, 1, true).unwrap();

    assert_eq!(core.players[&1].inventory.count_item(BlockId::Wood), 0);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Planks), 0);
    assert_eq!(
        core.players[&1].cursor_item,
        Some(ItemStack::new(BlockId::Planks, 4))
    );
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::InventorySync { inv, .. }
        ) if inv.cursor == Some(PlayerItemStack {
            block: BlockId::Planks.to_u8(),
            count: 4,
            durability: 0,
            meta_id: 0,
        })
    )));
}

#[test]
fn crafting_rejects_cursor_overflow_without_consuming_ingredients() {
    let mut core = test_core();
    core.add_player(1, "Crafter".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    {
        let player = core.players.get_mut(&1).unwrap();
        player.inventory.add_item(BlockId::Wood, 1);
        player.cursor_item = Some(ItemStack::new(BlockId::Planks, 64));
    }
    let pattern = [BlockId::Wood.to_u8(), 0, 0, 0];

    assert_eq!(
        core.handle_craft_recipe(1, 2, &pattern, 1, true),
        Err("Cursor cannot hold crafting output")
    );
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Wood), 1);
    assert_eq!(
        core.players[&1].cursor_item,
        Some(ItemStack::new(BlockId::Planks, 64))
    );
}

#[test]
fn fishing_accepts_water_kelp_and_seagrass() {
    for water_block in [BlockId::Water, BlockId::Kelp, BlockId::Seagrass] {
        let mut core = test_core();
        core.add_player(1, "Fisher".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
        core.set_player_held_item(1, Some(BlockId::FishingRod.to_u8()));
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        let bobber = IVec3::new(9, 50, 8);
        core.world
            .set_block(DimensionId::Overworld, bobber, water_block);

        core.handle_fishing_action(
            1,
            0,
            0,
            bobber.x as f32 + 0.5,
            bobber.y as f32 + 0.5,
            bobber.z as f32 + 0.5,
        )
        .unwrap();
        core.sim_time = 3.0;

        assert!(core
            .handle_fishing_action(
                1,
                1,
                0,
                bobber.x as f32 + 0.5,
                bobber.y as f32 + 0.5,
                bobber.z as f32 + 0.5,
            )
            .is_ok(), "fishing should succeed in {water_block:?}");
    }
}

#[test]
fn food_consumption_updates_server_hunger_and_rejects_full_hunger() {
    let mut core = test_core();
    core.add_player(1, "Surv".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    {
        let player = core.players.get_mut(&1).unwrap();
        player.hunger = 10.0;
        player.saturation = 2.0;
        player.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Bread, 1));
    }

    core.handle_consume_held_item(1).unwrap();

    assert_eq!(core.players[&1].hunger, 15.0);
    assert_eq!(core.players[&1].saturation, 8.0);
    assert!(core.players[&1].inventory.hotbar[0].is_none());
    assert!(core.drain_outgoing().iter().any(|event| matches!(
        event,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::PlayerVitalsSync { hunger: 15.0, .. }
        )
    )));

    core.players.get_mut(&1).unwrap().hunger = 20.0;
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Bread, 1));
    assert!(core.handle_consume_held_item(1).is_err());
    assert_eq!(core.players[&1].inventory.hotbar[0].unwrap().block, BlockId::Bread);
}

#[test]
fn spawn_mob_uses_server_inventory_not_stale_player_data() {
    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Surv".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::PigSpawnEgg, 1));
    core.drain_outgoing();

    core.handle_client_packet(
        1,
        crate::features::net::protocol::ClientPacket::SpawnMob {
            kind: crate::features::entities::MobKind::Pig as u8,
            x: 9.0,
            y: 50.0,
            z: 9.0,
        },
        None,
        false,
    )
    .unwrap();
    assert_eq!(core.entities.overworld_mobs.mobs.len(), 1);
    assert!(core.players[&1].inventory.hotbar[0].is_none());
}

#[test]
fn server_core_on_player_join_emits_full_initial_sync() {
    let mut core = test_core();
    core.on_player_join(1, "Joiner".into(), None, false, true, false, &[]);
    let out = core.drain_outgoing();
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::LoginSuccess { .. }))));
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVitalsSync { .. }))));
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::PlayerPermissions { .. }))));
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::InventorySync { .. }))));
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::MobSnapshot { .. }))));
    assert!(out.iter().any(|o| matches!(o, ServerOutgoing::Broadcast(ServerPacket::PlayerJoined { id: 1, .. }))));
}

#[test]
fn chest_damaged_tools_and_stacking_preserve_durability_without_loss() {
    let mut chest = crate::features::world::ChestData::new();
    let pick1 = ItemStack::with_durability(BlockId::IronPickaxe, 1, 77);
    let pick2 = ItemStack::with_durability(BlockId::IronPickaxe, 1, 42);
    assert_eq!(chest.add_stack(pick1), 0);
    assert_eq!(chest.add_stack(pick2), 0);
    assert_eq!(chest.items[0], Some(pick1));
    assert_eq!(chest.items[1], Some(pick2));

    let mut held = Some(pick1);
    crate::features::player::Inventory::handle_slot_left_click(&mut chest.items[1], &mut held);
    assert_eq!(chest.items[1], Some(pick1));
    assert_eq!(held, Some(pick2));
}

#[test]
fn dedicated_server_persists_and_reloads_chests_and_furnaces() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "rustcraft_cnt_persist_{}_{}",
        std::process::id(),
        unique
    ));
    let cfg = ServerCoreConfig {
        level_seed: 777, motd: String::new(), max_players: 4, pvp: true,
        default_gamemode: 0, force_gamemode: false,
        op_permission_level: PermissionLevel::Owner, allow_spawn_command: false,
        difficulty: "normal".to_string(), view_distance: 4,
        spawn_pos: (8.5, 50.0, 8.5), level_name: "cnt_test".to_string(),
        auto_save_interval_secs: 60, skeleton_arrows_pickup: true,
        arrow_despawn_seconds: 30.0,
        ..ServerCoreConfig::default()
    };
    let pos = IVec3::new(9, 50, 8);
    let fpos = IVec3::new(10, 50, 8);
    {
        let mut core = ServerCore::new(
            cfg.clone(),
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Directory(root.clone()),
        );
        let mut chest = crate::features::world::ChestData::new();
        chest.items[0] = Some(ItemStack::with_durability(BlockId::DiamondPickaxe, 1, 123));
        chest.items[5] = Some(ItemStack::new(BlockId::Emerald, 12));
        core.sim.chests.insert((DimensionId::Overworld, pos), chest);
        core.sim.furnaces.insert(
            (DimensionId::Overworld, fpos),
            crate::features::world::FurnaceData {
                input: Some(ItemStack::new(BlockId::IronOre, 4)),
                fuel: Some(ItemStack::new(BlockId::CoalOre, 2)),
                output: Some(ItemStack::new(BlockId::IronIngot, 1)),
                burn_time_remaining: 15.0,
                burn_time_total: 80.0,
                cook_progress: 3.5,
            },
        );
        core.save_world().unwrap();
    }
    let reloaded = ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Directory(root.clone()),
    );
    let c = &reloaded.sim.chests[&(DimensionId::Overworld, pos)];
    assert_eq!(c.items[0], Some(ItemStack::with_durability(BlockId::DiamondPickaxe, 1, 123)));
    assert_eq!(c.items[5], Some(ItemStack::new(BlockId::Emerald, 12)));
    let f = &reloaded.sim.furnaces[&(DimensionId::Overworld, fpos)];
    assert_eq!(f.output, Some(ItemStack::new(BlockId::IronIngot, 1)));
    assert!((f.cook_progress - 3.5).abs() < 1e-4);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn uninitialized_remote_chest_does_not_generate_fake_client_loot() {
    let mut remote = crate::features::world::World::new_client(DimensionId::Overworld);
    let chest = remote.get_or_create_chest(IVec3::new(10, 50, 10));
    assert!(chest.items.iter().all(Option::is_none));
}

#[test]
fn breaking_populated_chest_drops_all_items_and_cleans_up_container() {
    let mut core = test_core();
    core.add_player(1, "Miner".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players
        .get_mut(&1)
        .unwrap()
        .loaded_chunks
        .insert((DimensionId::Overworld, 0, 0));
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let pos = IVec3::new(9, 50, 8);
    core.world.set_block(DimensionId::Overworld, pos, BlockId::Chest);

    let mut chest = crate::features::world::ChestData::new();
    chest.items[0] = Some(ItemStack::new(BlockId::Diamond, 4));
    chest.items[11] = Some(ItemStack::new(BlockId::Torch, 16));
    chest.items[26] = Some(ItemStack::new(BlockId::IronIngot, 7));
    core.sim.chests.insert((DimensionId::Overworld, pos), chest);
    core.drain_outgoing();

    core.handle_start_mining(1, 0, pos.x, pos.y, pos.z);
    core.sim_time += 10.0;
    core.handle_block_change(1, 0, pos.x, pos.y, pos.z, BlockId::Air.to_u8())
        .unwrap();

    assert!(!core.sim.chests.contains_key(&(DimensionId::Overworld, pos)));
    assert!(!core.sim.container_revs.contains_key(&(DimensionId::Overworld, pos)));

    let mut counts: std::collections::HashMap<BlockId, u32> = std::collections::HashMap::new();
    for item in &core.entities.items {
        *counts.entry(item.block).or_insert(0) += item.count as u32;
    }
    assert_eq!(counts.get(&BlockId::Diamond), Some(&4));
    assert_eq!(counts.get(&BlockId::Torch), Some(&16));
    assert_eq!(counts.get(&BlockId::IronIngot), Some(&7));
    assert_eq!(counts.get(&BlockId::Chest), Some(&1));

    // Must not emit a ghost empty ContainerSync for the broken chest.
    let out = core.drain_outgoing();
    assert!(!out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ToPlayer(_, ServerPacket::ContainerSync { x, y, z, .. })
            if *x == pos.x && *y == pos.y && *z == pos.z
    )));
}

#[test]
fn breaking_populated_furnace_drops_input_fuel_output_and_cleans_up() {
    let mut core = test_core();
    core.add_player(1, "Smelter".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let pos = IVec3::new(9, 50, 8);
    core.world
        .set_block(DimensionId::Overworld, pos, BlockId::FurnaceLit);
    core.sim.furnaces.insert(
        (DimensionId::Overworld, pos),
        crate::features::world::FurnaceData {
            input: Some(ItemStack::new(BlockId::IronOre, 5)),
            fuel: Some(ItemStack::new(BlockId::CoalOre, 3)),
            output: Some(ItemStack::new(BlockId::IronIngot, 2)),
            burn_time_remaining: 20.0,
            burn_time_total: 80.0,
            cook_progress: 4.0,
        },
    );

    core.handle_start_mining(1, 0, pos.x, pos.y, pos.z);
    core.sim_time += 10.0;
    core.handle_block_change(1, 0, pos.x, pos.y, pos.z, BlockId::Air.to_u8())
        .unwrap();

    assert!(!core.sim.furnaces.contains_key(&(DimensionId::Overworld, pos)));
    let mut counts: std::collections::HashMap<BlockId, u32> = std::collections::HashMap::new();
    for item in &core.entities.items {
        *counts.entry(item.block).or_insert(0) += item.count as u32;
    }
    assert_eq!(counts.get(&BlockId::IronOre), Some(&5));
    assert_eq!(counts.get(&BlockId::CoalOre), Some(&3));
    assert_eq!(counts.get(&BlockId::IronIngot), Some(&2));
    assert_eq!(counts.get(&BlockId::Furnace), Some(&1));
}

#[test]
fn explosion_destroying_chest_and_furnace_drops_all_stored_contents() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let chest_pos = IVec3::new(8, 50, 8);
    let furnace_pos = IVec3::new(9, 50, 8);
    core.world
        .set_block(DimensionId::Overworld, chest_pos, BlockId::Chest);
    core.world
        .set_block(DimensionId::Overworld, furnace_pos, BlockId::Furnace);

    let mut chest = crate::features::world::ChestData::new();
    chest.items[2] = Some(ItemStack::new(BlockId::Emerald, 9));
    core.sim
        .chests
        .insert((DimensionId::Overworld, chest_pos), chest);
    core.sim.furnaces.insert(
        (DimensionId::Overworld, furnace_pos),
        crate::features::world::FurnaceData {
            input: Some(ItemStack::new(BlockId::GoldOre, 6)),
            fuel: Some(ItemStack::new(BlockId::CoalOre, 2)),
            output: Some(ItemStack::new(BlockId::GoldIngot, 1)),
            burn_time_remaining: 10.0,
            burn_time_total: 80.0,
            cook_progress: 1.0,
        },
    );

    super::simulation::explode(&mut core, DimensionId::Overworld, IVec3::new(8, 50, 9), 3.5);

    assert!(!core.sim.chests.contains_key(&(DimensionId::Overworld, chest_pos)));
    assert!(!core.sim.furnaces.contains_key(&(DimensionId::Overworld, furnace_pos)));
    let mut counts: std::collections::HashMap<BlockId, u32> = std::collections::HashMap::new();
    for item in &core.entities.items {
        *counts.entry(item.block).or_insert(0) += item.count as u32;
    }
    assert_eq!(counts.get(&BlockId::Emerald), Some(&9));
    assert_eq!(counts.get(&BlockId::GoldOre), Some(&6));
    assert_eq!(counts.get(&BlockId::CoalOre), Some(&2));
    assert_eq!(counts.get(&BlockId::GoldIngot), Some(&1));
}

#[test]
fn adjacent_beds_pair_and_break_independently() {
    use crate::features::blocks::{decode_bed_meta, STAIR_FACING_NORTH};

    let mut core = test_core();
    let _ = core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    for x in 7..=11 {
        for z in 6..=9 {
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 49, z), BlockId::Stone);
            core.world
                .set_block(DimensionId::Overworld, IVec3::new(x, 50, z), BlockId::Air);
        }
    }
    core.add_player(1, "Sleeper".into(), Some(0), false, (8.5, 50.0, 9.5), 0);
    core.players.get_mut(&1).unwrap().yaw = -std::f32::consts::FRAC_PI_2;
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Bed, 2));
    core.drain_outgoing();

    let b1_foot = IVec3::new(8, 50, 8);
    let b1_head = IVec3::new(8, 50, 7);
    let b2_foot = IVec3::new(9, 50, 8);
    let b2_head = IVec3::new(9, 50, 7);

    // Place Bed 1 (foot then head)
    core.handle_block_change(1, 0, b1_foot.x, b1_foot.y, b1_foot.z, BlockId::Bed.to_u8())
        .unwrap();
    core.handle_block_change(1, 0, b1_head.x, b1_head.y, b1_head.z, BlockId::Bed.to_u8())
        .unwrap();
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Bed), 1);

    // Place Bed 2 directly side-by-side next to Bed 1 (foot then head)
    core.handle_block_change(1, 0, b2_foot.x, b2_foot.y, b2_foot.z, BlockId::Bed.to_u8())
        .unwrap();
    core.handle_block_change(1, 0, b2_head.x, b2_head.y, b2_head.z, BlockId::Bed.to_u8())
        .unwrap();
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Bed), 0);

    // Both beds must have explicit North facing with distinct foot + head (pillow) halves
    assert_eq!(
        decode_bed_meta(core.world.get_fluid_meta(DimensionId::Overworld, b1_foot)),
        Some((STAIR_FACING_NORTH, false))
    );
    assert_eq!(
        decode_bed_meta(core.world.get_fluid_meta(DimensionId::Overworld, b1_head)),
        Some((STAIR_FACING_NORTH, true))
    );
    assert_eq!(
        decode_bed_meta(core.world.get_fluid_meta(DimensionId::Overworld, b2_foot)),
        Some((STAIR_FACING_NORTH, false))
    );
    assert_eq!(
        decode_bed_meta(core.world.get_fluid_meta(DimensionId::Overworld, b2_head)),
        Some((STAIR_FACING_NORTH, true))
    );

    // Break Bed 1 foot -> must remove Bed 1 completely, drop 1 Bed, and keep Bed 2 intact!
    core.handle_start_mining(1, 0, b1_foot.x, b1_foot.y, b1_foot.z);
    core.sim_time += 2.0;
    core.handle_block_change(1, 0, b1_foot.x, b1_foot.y, b1_foot.z, BlockId::Air.to_u8())
        .unwrap();
    assert_eq!(core.world.get_block(DimensionId::Overworld, b1_foot), BlockId::Air);
    assert_eq!(core.world.get_block(DimensionId::Overworld, b1_head), BlockId::Air);
    assert_eq!(core.world.get_block(DimensionId::Overworld, b2_foot), BlockId::Bed);
    assert_eq!(core.world.get_block(DimensionId::Overworld, b2_head), BlockId::Bed);
    assert_eq!(
        core.entities
            .items
            .iter()
            .filter(|i| i.block == BlockId::Bed)
            .map(|i| i.count as u32)
            .sum::<u32>(),
        1
    );

    // Break Bed 2 head -> must remove Bed 2 completely and drop a 2nd Bed!
    core.handle_start_mining(1, 0, b2_head.x, b2_head.y, b2_head.z);
    core.sim_time += 2.0;
    core.handle_block_change(1, 0, b2_head.x, b2_head.y, b2_head.z, BlockId::Air.to_u8())
        .unwrap();
    assert_eq!(core.world.get_block(DimensionId::Overworld, b2_foot), BlockId::Air);
    assert_eq!(core.world.get_block(DimensionId::Overworld, b2_head), BlockId::Air);
    assert_eq!(
        core.entities
            .items
            .iter()
            .filter(|i| i.block == BlockId::Bed)
            .map(|i| i.count as u32)
            .sum::<u32>(),
        2
    );
}

#[test]
fn chained_crafting_without_reopening_ui_uses_cursor_items_and_stashes_previous_cursor() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Crafter".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Wood, 1));

    // 1) Craft Wood -> 4x Planks to cursor (to_cursor = true)
    let wood_pattern = [BlockId::Wood.to_u8(), 0, 0, 0];
    core.handle_craft_recipe(1, 2, &wood_pattern, 1, true)
        .expect("Wood -> Planks should succeed");
    assert_eq!(
        core.players[&1].cursor_item,
        Some(ItemStack::new(BlockId::Planks, 4))
    );
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Wood), 0);

    // 2) Immediately craft 2x Planks -> 4x Stick without closing/reopening UI
    //    (Planks are still in server cursor_item; leftover 2 Planks must stash to inventory, Sticks go to cursor)
    let stick_pattern = [BlockId::Planks.to_u8(), 0, BlockId::Planks.to_u8(), 0];
    core.handle_craft_recipe(1, 2, &stick_pattern, 1, true)
        .expect("Chained Planks -> Sticks from cursor must succeed without reopening UI");
    assert_eq!(
        core.players[&1].cursor_item,
        Some(ItemStack::new(BlockId::Stick, 4))
    );
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Planks), 2);
}

#[test]
fn furnace_progress_syncs_live_while_smelting() {
    let mut core = test_core();
    core.config.spawn_protection = 0;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let pos = IVec3::new(10, 50, 8);
    core.world.set_block(DimensionId::Overworld, pos, BlockId::Furnace);
    core.add_player(1, "Smelter".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.set_player_view_distance(1, 4);
    core.players
        .get_mut(&1)
        .unwrap()
        .loaded_chunks
        .insert((DimensionId::Overworld, 0, 0));

    let mut furnace = crate::features::world::FurnaceData::new();
    furnace.input = Some(ItemStack::new(BlockId::IronOre, 2));
    furnace.fuel = Some(ItemStack::new(BlockId::CoalOre, 1));
    core.sim.furnaces.insert((DimensionId::Overworld, pos), furnace);

    // First tick ignites furnace (toggled=true); drain initial syncs
    core.tick(0.05);
    let _ = core.drain_outgoing();

    // Subsequent ticks within 0.25s (before item finishes) must emit live ContainerSync with cook_progress > 0
    for _ in 0..5 {
        core.tick(0.05);
    }
    let out = core.drain_outgoing();
    assert!(
        out.iter().any(|ev| matches!(
            ev,
            ServerOutgoing::ToPlayer(1, ServerPacket::ContainerSync {
                kind: 2,
                x: 10,
                y: 50,
                z: 8,
                furnace: Some(f),
                ..
            }) if f.cook_progress > 0.0 && f.burn_time_remaining > 0.0
        )),
        "active furnace must periodically sync live burn/cook progress to nearby viewers"
    );
}

#[test]
fn placing_block_in_lava_replaces_fluid_and_consumes_item() {
    let mut core = test_core();
    core.config.spawn_protection = 0;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let pos = IVec3::new(10, 50, 8);
    core.world.set_block(DimensionId::Overworld, pos, BlockId::Lava);
    core.add_player(1, "Builder".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
        Some(ItemStack::new(BlockId::Cobblestone, 2));

    core.handle_block_change(1, 0, pos.x, pos.y, pos.z, BlockId::Cobblestone.to_u8())
        .expect("placing cobblestone into lava must succeed");
    assert_eq!(core.world.get_block(DimensionId::Overworld, pos), BlockId::Cobblestone);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Cobblestone), 1);
}

#[test]
fn offhand_torch_placement_works_with_tool_in_main_hand() {
    let mut core = test_core();
    core.config.spawn_protection = 0;
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    let pos = IVec3::new(10, 50, 8);
    core.world.set_block(DimensionId::Overworld, pos, BlockId::Air);
    core.add_player(1, "Miner".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    {
        let p = core.players.get_mut(&1).unwrap();
        p.inventory.hotbar[0] = Some(ItemStack::new(BlockId::DiamondPickaxe, 1));
        p.inventory.offhand = Some(ItemStack::new(BlockId::Torch, 3));
    }

    core.handle_block_change(1, 0, pos.x, pos.y, pos.z, BlockId::Torch.to_u8())
        .expect("placing torch from offhand while holding tool in main hand must succeed");
    assert_eq!(core.world.get_block(DimensionId::Overworld, pos), BlockId::Torch);
    assert_eq!(
        core.players[&1].inventory.offhand,
        Some(ItemStack::new(BlockId::Torch, 2))
    );
}

#[test]
fn batch_craft_recipe_crafts_multiple_batches_at_once() {
    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "BatchCrafter".into(), Some(0), true, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&1).unwrap().inventory.hotbar[0] = Some(ItemStack::new(BlockId::Wood, 4));

    let wood_pattern = [BlockId::Wood.to_u8(), 0, 0, 0];
    core.handle_craft_recipe(1, 2, &wood_pattern, 4, false)
        .expect("Batch Wood -> Planks x4 should succeed");

    assert_eq!(core.players[&1].cursor_item, None);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Wood), 0);
    assert_eq!(core.players[&1].inventory.count_item(BlockId::Planks), 16);
}

