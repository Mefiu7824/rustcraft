use super::*;
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;

fn assert_client_roundtrip(packet: ClientPacket) {
    let mut framed = packet.serialize();
    let packets = extract_packets(&mut framed).unwrap();
    assert_eq!(packets.len(), 1);
    assert_eq!(ClientPacket::deserialize(&packets[0]).unwrap(), packet);
}

fn assert_server_roundtrip(packet: ServerPacket) {
    let mut framed = packet.serialize();
    let packets = extract_packets(&mut framed).unwrap();
    assert_eq!(packets.len(), 1);
    assert_eq!(ServerPacket::deserialize(&packets[0]).unwrap(), packet);
}

#[test]
fn test_client_packets_roundtrip() {
    assert_client_roundtrip(ClientPacket::Handshake {
        protocol_version: PROTOCOL_VERSION,
        nickname: "TestMiner123".to_string(),
        platform: "linux".to_string(),
        client_version: "a1b2c3d".to_string(),
        connection_type: "tcp".to_string(),
    });
    assert_client_roundtrip(ClientPacket::PlayerMove {
        x: 10.5,
        y: 64.0,
        z: -20.25,
        yaw: 1.57,
        pitch: -0.2,
        is_sneaking: true,
        is_sprinting: false,
        is_blocking: false,
        dimension: 1,
        last_teleport_id: 77,
    });
    assert_client_roundtrip(ClientPacket::BlockChange {
        x: -4,
        y: 32,
        z: 9,
        block: 5,
        dimension: 1,
    });
    assert_client_roundtrip(ClientPacket::AttackPlayer {
        target_id: 101,
        damage: 6.5,
    });
    assert_client_roundtrip(ClientPacket::AttackMob {
        mob_id: 8,
        damage: 6.5,
    });
    assert_client_roundtrip(ClientPacket::SpawnMob {
        kind: MobKind::Zombie as u8,
        x: 12.5,
        y: 64.0,
        z: -7.25,
    });
    assert_client_roundtrip(ClientPacket::PlayerDeath {
        cause: crate::features::player::DeathCause::Fall,
    });
    assert_client_roundtrip(ClientPacket::Pong { seq: 42 });
    assert_client_roundtrip(ClientPacket::InventoryRearrange {
        base_rev: 9,
        inv: InventorySnapshot {
            selected_hotbar_slot: 3,
            hotbar: [Some(PlayerItemStack {
                block: 1,
                count: 32,
                durability: 12,
                meta_id: 0,
            }); 10],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            cursor: None,
        },
    });
    assert_client_roundtrip(ClientPacket::ViewDistance { chunks: 10 });
    assert_client_roundtrip(ClientPacket::PortalIgniteRequest {
        dimension: 0,
        x: 12,
        y: 65,
        z: -4,
    });
    assert_client_roundtrip(ClientPacket::PlayerRespawn);
    assert_client_roundtrip(ClientPacket::ShootArrow {
        dimension: 0,
        x: 1.0,
        y: 66.5,
        z: 2.0,
        vx: 15.0,
        vy: 3.0,
        vz: -8.0,
        damage: 6.0,
    });
    assert_client_roundtrip(ClientPacket::PickupArrow { arrow_id: 77 });
    assert_client_roundtrip(ClientPacket::DropItem {
        dimension: 1,
        x: 4.0,
        y: 65.0,
        z: 5.0,
        vx: 0.5,
        vy: 1.5,
        vz: -0.5,
        block: 3,
        count: 16,
    });
    assert_client_roundtrip(ClientPacket::PickupItem { item_id: 99 });
    assert_client_roundtrip(ClientPacket::ContainerAction {
        base_rev: 12,
        inv_rev: 34,
        dimension: 0,
        kind: 1,
        x: 1,
        y: 64,
        z: 2,
        inv: InventorySnapshot {
            selected_hotbar_slot: 2,
            hotbar: [None; 10],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            cursor: Some(PlayerItemStack {
                block: 3,
                count: 5,
                durability: 0,
                meta_id: 0,
            }),
        },
        chest: Some(ChestSnapshot {
            x: 1,
            y: 64,
            z: 2,
            items: [None; 27],
        }),
        furnace: None,
    });
    assert_client_roundtrip(ClientPacket::InteractBlock {
        dimension: 0,
        x: 9,
        y: 63,
        z: -12,
    });
    assert_client_roundtrip(ClientPacket::SelectHotbarSlot { slot: 4 });
    assert_client_roundtrip(ClientPacket::StartMining {
        dimension: 0,
        x: 5,
        y: 42,
        z: -3,
    });
    assert_client_roundtrip(ClientPacket::CraftRecipe {
        grid_size: 2,
        pattern: vec![5, 0, 0, 0],
        times: 1,
        to_cursor: true,
    });
    assert_client_roundtrip(ClientPacket::InteractMob { mob_id: 14 });
    assert_client_roundtrip(ClientPacket::VillagerTrade {
        mob_id: 18,
        trade_idx: 2,
    });
    assert_client_roundtrip(ClientPacket::FishingAction {
        action: 1,
        dimension: 0,
        x: 12.5,
        y: 20.0,
        z: -4.25,
    });
    assert_client_roundtrip(ClientPacket::ConsumeHeldItem);
    assert_client_roundtrip(ClientPacket::ClaimQuestReward { quest_idx: 7 });
    assert_client_roundtrip(ClientPacket::StatusRequest);
    assert_client_roundtrip(ClientPacket::EatingState { food_block: 19 });
}

#[test]
fn test_server_packets_roundtrip() {
    assert_server_roundtrip(ServerPacket::LoginSuccess {
        player_id: 42,
        spawn_x: 8.5,
        spawn_y: 65.0,
        spawn_z: 8.5,
        time_of_day: 120.0,
        gamemode: 0,
        permission_level: 4,
        allow_fly: true,
        view_distance: 8,
        dimension: 0,
    });
    assert_server_roundtrip(ServerPacket::PlayerPositions {
        updates: vec![PlayerPosUpdate {
            id: 2,
            x: 1.0,
            y: 64.0,
            z: 2.0,
            yaw: 0.5,
            pitch: -0.1,
            is_sneaking: false,
            is_sprinting: true,
            dimension: 1,
            is_dead: true,
        }],
    });
    assert_server_roundtrip(ServerPacket::BlockChange {
        x: 1,
        y: 64,
        z: -2,
        block: 8,
        meta: 5,
        dimension: 0,
    });
    assert_server_roundtrip(ServerPacket::Teleport {
        x: 10.0,
        y: 70.0,
        z: -5.0,
        dimension: 1,
        teleport_id: 99,
    });
    assert_server_roundtrip(ServerPacket::PlayerHurt {
        victim_id: 7,
        attacker_id: 3,
        damage: 4.5,
        knockback_x: 0.3,
        knockback_z: -0.2,
    });
    assert_server_roundtrip(ServerPacket::PlayerVitalsSync {
        health: 16.0,
        max_health: 20.0,
        hunger: 14.0,
        max_hunger: 20.0,
        saturation: 3.5,
        exhaustion: 1.0,
        air: 8.0,
        max_air: 10.0,
        death_cause: crate::features::player::DeathCause::Fall as u8,
        fire_timer: 2.5,
    });
    assert_server_roundtrip(ServerPacket::ChatMessage {
        sender: "SwiftMiner".to_string(),
        text: "Hello RustCraft multiplayer!".to_string(),
        is_system: false,
    });
    assert_server_roundtrip(ServerPacket::ModSync {
        mods: vec![ModSyncEntry {
            mod_id: "emerald_expansion".to_string(),
            content: r#"{"id":"emerald_expansion","name":"Emerald Expansion"}"#.to_string(),
        }],
    });
    assert_server_roundtrip(ServerPacket::Ping { seq: 42 });
    assert_server_roundtrip(ServerPacket::QuestProgressSync {
        data: vec![1, 2, 3, 4],
    });
    assert_server_roundtrip(ServerPacket::StatusResponse {
        motd: "RustCraft Survival".to_string(),
        player_count: 3,
        max_players: 20,
        protocol_version: PROTOCOL_VERSION,
    });
    assert_server_roundtrip(ServerPacket::ServerFeatures {
        enable_rether: false,
        enable_quests: true,
        enable_minimap: false,
        enable_worldmap: true,
        worldmap_full_visibility: true,
        worldmap_max_zoom_out: 3,
        pause_should_stop_player: true,
        enable_villager_trading: false,
        spawn_protection: 24,
        world_spawn_x: -12,
        world_spawn_z: 48,
    });
    assert_server_roundtrip(ServerPacket::ServerFeatures {
        enable_rether: true,
        enable_quests: true,
        enable_minimap: true,
        enable_worldmap: true,
        worldmap_full_visibility: false,
        worldmap_max_zoom_out: 3,
        pause_should_stop_player: false,
        enable_villager_trading: true,
        spawn_protection: 16,
        world_spawn_x: 8,
        world_spawn_z: 8,
    });
    assert_server_roundtrip(ServerPacket::WorldMapTileData {
        dimension: 0,
        zoom: 2,
        tx: -4,
        tz: 7,
        compressed_rgb: vec![0x78, 0x9C, 0x01, 0x02],
    });
    assert_server_roundtrip(ServerPacket::AchievementProgressSync {
        data: crate::features::player::AchievementProgress::default()
            .encode()
            .to_vec(),
    });
    assert_client_roundtrip(ClientPacket::WorldMapTileRequest {
        dimension: 0,
        zoom: 1,
        tiles: vec![(0, 0), (-1, 2), (3, -5)],
    });
    assert_server_roundtrip(ServerPacket::MobSnapshot {
        mobs: vec![MobSyncEntry {
            id: 8,
            kind: 2,
            x: 1.0,
            y: 64.0,
            z: -3.0,
            yaw: 0.5,
            health: 4.0,
            is_dead: false,
            walk_phase: 1.25,
            is_baby: false,
            wool_color: 0,
            is_sheared: false,
            is_puffed: false,
            fuse: 0.0,
            is_ignited: false,
            dimension: 1,
            custom_name: Some("Shopkeeper".to_string()),
            flags: MOB_FLAG_NO_AI | MOB_FLAG_INVULNERABLE | MOB_FLAG_NAME_VISIBLE,
            skin_hash: Some([0xAB; 32]),
        }],
    });
    assert_server_roundtrip(ServerPacket::PlayerData {
        data: Some(PlayerData {
            x: 2.0,
            y: 70.0,
            z: -4.0,
            health: 17.0,
            max_health: 20.0,
            hunger: 13.0,
            max_hunger: 20.0,
            saturation: 2.5,
            exhaustion: 0.5,
            air: 20.0,
            selected_hotbar_slot: 3,
            hotbar: [Some(PlayerItemStack {
                block: 1,
                count: 32,
                durability: 12,
                meta_id: 0,
            }); 10],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            spawn_point: Some((10, 64, -8)),
            dimension: 0,
            gamemode: 0,
        }),
    });
    assert_server_roundtrip(ServerPacket::PlayerPermissions {
        gamemode: 1,
        permission_level: 3,
        allow_fly: true,
    });
    assert_server_roundtrip(ServerPacket::PlayerCommandEffect {
        effect: 2,
        amplifier: 1,
        duration: 30.0,
    });
    assert_server_roundtrip(ServerPacket::ChunkData {
        dimension: 0,
        cx: -3,
        cz: 7,
        compressed: vec![1, 2, 3, 4, 5],
    });
    assert_server_roundtrip(ServerPacket::ChunkUnload {
        dimension: 1,
        cx: -3,
        cz: 7,
    });
    let portal = PortalLinkEntry {
        id: 1,
        overworld: PortalFrameEntry {
            dimension: 0,
            origin_x: 10,
            origin_y: 64,
            origin_z: 12,
            width: 2,
            height: 3,
            axis: 0,
        },
        rether: PortalFrameEntry {
            dimension: 1,
            origin_x: 1,
            origin_y: 32,
            origin_z: 1,
            width: 2,
            height: 3,
            axis: 1,
        },
    };
    assert_server_roundtrip(ServerPacket::PortalSync { portals: vec![portal] });
    assert_server_roundtrip(ServerPacket::PortalAdded { portal });
    assert_server_roundtrip(ServerPacket::PortalRemoved { portal_id: 1 });
    assert_server_roundtrip(ServerPacket::PlayerState {
        player_id: 9,
        is_dead: true,
        dimension: 1,
    });
    assert_server_roundtrip(ServerPacket::ArrowSync {
        arrows: vec![ArrowEntry {
            id: 55,
            dimension: 0,
            x: 1.0,
            y: 65.0,
            z: 2.0,
            velocity_x: 10.0,
            velocity_y: 1.0,
            velocity_z: 0.0,
            shooter_is_player: false,
            in_ground: false,
            lifetime: 12.5,
            damage: 4.0,
        }],
    });
    assert_server_roundtrip(ServerPacket::ArrowHitPlayer {
        arrow_id: 55,
        damage: 4.0,
        knockback_x: 0.4,
        knockback_z: -0.2,
    });
    assert_server_roundtrip(ServerPacket::InventorySync {
        rev: 42,
        inv: InventorySnapshot {
            selected_hotbar_slot: 1,
            hotbar: [None; 10],
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            cursor: None,
        },
    });
    assert_server_roundtrip(ServerPacket::ItemSync {
        items: vec![WorldItemEntry {
            id: 11,
            dimension: 0,
            x: 3.0,
            y: 64.0,
            z: -2.0,
            velocity_x: 0.1,
            velocity_y: 0.2,
            velocity_z: 0.3,
            block: 7,
            count: 4,
            pickup_delay: 0.5,
            age: 12.0,
        }],
    });
    assert_server_roundtrip(ServerPacket::WorldEvent {
        event_kind: 3,
        dimension: 0,
        x: 5.0,
        y: 64.0,
        z: 5.0,
        param: 42,
    });
    assert_server_roundtrip(ServerPacket::ContainerSync {
        rev: 15,
        dimension: 0,
        kind: 2,
        x: 7,
        y: 8,
        z: 9,
        chest: None,
        furnace: Some(FurnaceSnapshot {
            x: 7,
            y: 8,
            z: 9,
            input: None,
            fuel: None,
            output: None,
            burn_time_remaining: 1.0,
            burn_time_total: 2.0,
            cook_progress: 0.5,
        }),
    });
    assert_server_roundtrip(ServerPacket::WeatherSync {
        weather: WorldSnapshot::default().weather,
    });
    assert_server_roundtrip(ServerPacket::TntSync {
        tnts: vec![PrimedTntEntry {
            dimension: 0,
            x: 1.5,
            y: 65.0,
            z: -2.5,
            velocity_x: 0.0,
            velocity_y: 1.0,
            velocity_z: 0.0,
            fuse: 2.5,
        }],
    });
}

#[test]
fn v5_bounds_and_non_finite_values_are_rejected() {
    let mut pw = PacketWriter::new(0x98);
    pw.write_u8(0);
    pw.write_i32(0);
    pw.write_i32(0);
    pw.write_u32((MAX_COMPRESSED_CHUNK_BYTES + 1) as u32);
    let mut oversized_chunk = pw.finish();
    let payload = extract_packets(&mut oversized_chunk).unwrap().pop().unwrap();
    assert_eq!(
        ServerPacket::deserialize(&payload),
        Err("Compressed chunk payload exceeds maximum size")
    );

    let mut pw_portal = PacketWriter::new(0x9A);
    pw_portal.write_u16((MAX_SYNCED_PORTALS + 1) as u16);
    let mut oversized_portals = pw_portal.finish();
    let payload = extract_packets(&mut oversized_portals).unwrap().pop().unwrap();
    assert_eq!(
        ServerPacket::deserialize(&payload),
        Err("Portal sync exceeds maximum portal count")
    );

    let nan_arrow = ServerPacket::ArrowSync {
        arrows: vec![ArrowEntry {
            id: 1,
            dimension: 0,
            x: f32::NAN,
            y: 0.0,
            z: 0.0,
            velocity_x: 0.0,
            velocity_y: 0.0,
            velocity_z: 0.0,
            shooter_is_player: false,
            in_ground: false,
            lifetime: 1.0,
            damage: 2.0,
        }],
    };
    let mut frame = nan_arrow.serialize();
    let payload = extract_packets(&mut frame).unwrap().pop().unwrap();
    assert_eq!(
        ServerPacket::deserialize(&payload),
        Err("Arrow sync contains non-finite values")
    );

    let mut nan_weather = WorldSnapshot::default().weather;
    nan_weather.rain_strength = f32::INFINITY;
    let mut frame = ServerPacket::WeatherSync { weather: nan_weather }.serialize();
    let payload = extract_packets(&mut frame).unwrap().pop().unwrap();
    assert_eq!(
        ServerPacket::deserialize(&payload),
        Err("World snapshot contains non-finite values")
    );
}

#[test]
fn packet_extraction_handles_fragmented_and_oversized_frames() {
    let mut frame = ClientPacket::Ping { seq: 42 }.serialize();
    let suffix = frame.split_off(6);
    assert!(extract_packets(&mut frame).unwrap().is_empty());
    frame.extend_from_slice(&suffix);
    assert_eq!(
        ClientPacket::deserialize(&extract_packets(&mut frame).unwrap()[0]).unwrap(),
        ClientPacket::Ping { seq: 42 }
    );

    let mut oversized = ((MAX_PACKET_SIZE as u32) + 1).to_le_bytes().to_vec();
    assert_eq!(
        extract_packets(&mut oversized),
        Err("Invalid packet frame length")
    );
    assert!(oversized.is_empty());
}

#[test]
fn block_break_progress_and_stop_mining_roundtrip() {
    assert_client_roundtrip(ClientPacket::StopMining);
    assert_server_roundtrip(ServerPacket::BlockBreakProgress {
        breaker_id: 7,
        dimension: 0,
        x: 12,
        y: 34,
        z: -56,
        stage: 6,
    });
}

#[test]
fn player_skin_packets_roundtrip_and_reject_oversized_before_allocating() {
    use crate::features::player::MAX_SKIN_WIRE_BYTES;
    use super::types::SkinPayload;

    assert_client_roundtrip(ClientPacket::PlayerSkin {
        variant: 1,
        png_data: SkinPayload(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]),
    });
    assert_server_roundtrip(ServerPacket::PlayerSkinSync {
        player_id: 99,
        skin_data: SkinPayload(b"RCSK\x01\x00\x00\x00test".to_vec()),
    });
    assert_server_roundtrip(ServerPacket::PlayerSkinSync {
        player_id: 99,
        skin_data: SkinPayload(Vec::new()),
    });

    // Craft a raw ClientPacket::PlayerSkin (0x24) declaring > MAX_SKIN_WIRE_BYTES (65_536) bytes
    // with only 4 bytes following: decoder must reject the declared length BEFORE allocating.
    let mut bad_client = Vec::new();
    bad_client.push(0x24);
    bad_client.push(0); // variant
    bad_client.extend_from_slice(&((MAX_SKIN_WIRE_BYTES as u32) + 1).to_le_bytes());
    bad_client.extend_from_slice(&[0u8; 4]);
    assert!(ClientPacket::deserialize(&bad_client).is_err());

    // Same pre-allocation cap check for ServerPacket::PlayerSkinSync (0xAD).
    let mut bad_server = Vec::new();
    bad_server.push(0xAD);
    bad_server.extend_from_slice(&42u32.to_le_bytes());
    bad_server.extend_from_slice(&((MAX_SKIN_WIRE_BYTES as u32) + 1).to_le_bytes());
    bad_server.extend_from_slice(&[0u8; 4]);
    assert!(ServerPacket::deserialize(&bad_server).is_err());
}

#[test]
fn f3_ui_teams_items_and_fx_packets_roundtrip_and_validate_floats() {
    assert_client_roundtrip(ClientPacket::ScriptModalAction {
        modal_id: "sky_shop".to_string(),
        action_kind: 0,
        index: 12,
        button: 1,
    });
    assert_client_roundtrip(ClientPacket::UseHeldItem {
        dimension: 1,
        target_block: Some((4, 64, -7)),
    });
    assert_client_roundtrip(ClientPacket::UseHeldItem {
        dimension: 0,
        target_block: None,
    });

    let mut hotbar = [None; 10];
    hotbar[0] = Some(PlayerItemStack {
        block: 14,
        count: 3,
        durability: 250,
        meta_id: 77,
    });
    assert_client_roundtrip(ClientPacket::InventoryRearrange {
        base_rev: 5,
        inv: InventorySnapshot {
            selected_hotbar_slot: 0,
            hotbar,
            main: [None; 27],
            armor: [None; 4],
            offhand: None,
            cursor: None,
        },
    });

    for op in [
        HudOverlayOp::ShowTitle {
            title: "WAVE 3".to_string(),
            subtitle: "Boss incoming".to_string(),
            fade_in: 0.25,
            stay: 2.0,
            fade_out: 0.5,
        },
        HudOverlayOp::ActionBar {
            text: "+25 Coins".to_string(),
            duration: 1.5,
        },
        HudOverlayOp::SetSidebar {
            title: "BedWars".to_string(),
            lines: vec!["Red: ALIVE".to_string(), "Blue: 2 left".to_string()],
        },
        HudOverlayOp::ClearSidebar,
        HudOverlayOp::UpsertBossBar {
            bar_id: "dragon".to_string(),
            title: "Elder Dragon".to_string(),
            progress: 0.65,
            color: [220, 60, 120],
        },
        HudOverlayOp::RemoveBossBar {
            bar_id: "dragon".to_string(),
        },
    ] {
        assert_server_roundtrip(ServerPacket::HudOverlay { op });
    }

    assert_server_roundtrip(ServerPacket::ScriptModalOpen {
        modal_id: "shop".to_string(),
        title: "Merchant".to_string(),
        kind: ScriptModalKind::Grid {
            rows: 3,
            items: vec![ScriptModalGridItem {
                slot: 4,
                item: PlayerItemStack {
                    block: 10,
                    count: 1,
                    durability: 0,
                    meta_id: 42,
                },
            }],
        },
    });
    assert_server_roundtrip(ServerPacket::ScriptModalOpen {
        modal_id: "elder".to_string(),
        title: "Elder".to_string(),
        kind: ScriptModalKind::Dialog {
            speaker: "Elder".to_string(),
            portrait_skin: "villager".to_string(),
            text: "Choose your path.".to_string(),
            choices: vec![
                ScriptModalChoice {
                    choice_id: "accept".to_string(),
                    label: "Accept quest".to_string(),
                },
                ScriptModalChoice {
                    choice_id: "leave".to_string(),
                    label: "Later".to_string(),
                },
            ],
        },
    });
    assert_server_roundtrip(ServerPacket::ScriptModalClose {
        modal_id: "shop".to_string(),
    });
    assert_server_roundtrip(ServerPacket::ItemMetaSync {
        entries: vec![ItemMetaEntry {
            meta_id: 42,
            name: "Dash Wand".to_string(),
            lore: vec!["Right-click to leap".to_string()],
            tag: "dash_wand".to_string(),
            glint: true,
            unbreakable: true,
            color: Some([80, 210, 255]),
        }],
    });
    assert_server_roundtrip(ServerPacket::TeamSync {
        teams: vec![TeamEntry {
            id: "red".to_string(),
            prefix: "RED".to_string(),
            color: [235, 70, 70],
            friendly_fire: false,
        }],
        assignments: vec![TeamMemberEntry {
            player_id: 7,
            team_id: "red".to_string(),
        }],
    });
    assert_server_roundtrip(ServerPacket::CustomSound {
        sound_name: "uiclick".to_string(),
        x: 10.0,
        y: 64.0,
        z: -3.5,
        is_3d: true,
        volume: 0.9,
        pitch: 1.25,
    });
    assert_server_roundtrip(ServerPacket::ParticleBurst {
        kind: "flame".to_string(),
        dimension: 0,
        x: 2.0,
        y: 65.0,
        z: 4.0,
        count: 24,
        spread: 0.6,
        r: 255,
        g: 140,
        b: 30,
    });
    assert_server_roundtrip(ServerPacket::PlayerVelocity {
        vx: 1.5,
        vy: 11.0,
        vz: -2.0,
    });

    let mut nan_bar = ServerPacket::HudOverlay {
        op: HudOverlayOp::UpsertBossBar {
            bar_id: "bad".to_string(),
            title: "Bad".to_string(),
            progress: f32::NAN,
            color: [255, 0, 0],
        },
    }
    .serialize();
    let payload = extract_packets(&mut nan_bar).unwrap().pop().unwrap();
    assert!(ServerPacket::deserialize(&payload).is_err());
}

#[test]
fn f4_world_reset_holograms_and_npc_packets_roundtrip() {
    use super::types::SkinPayload;

    assert_server_roundtrip(ServerPacket::WorldReset {
        world_id: 3,
        env_dimension: 0,
        spawn_x: 0.5,
        spawn_y: 35.0,
        spawn_z: 0.5,
        time_of_day: 240.0,
    });

    assert_server_roundtrip(ServerPacket::HologramSync {
        ops: vec![
            HologramOp::Clear,
            HologramOp::Upsert(HologramEntry {
                id: 11,
                dimension: 0,
                x: 4.5,
                y: 37.5,
                z: 4.5,
                lines: vec!["&eGenerator".to_string(), "&fTier I".to_string()],
            }),
            HologramOp::Remove { id: 11 },
        ],
    });

    assert_server_roundtrip(ServerPacket::NpcSkinSync {
        skin_hash: [0xAB; 32],
        skin_data: SkinPayload(b"RCSK\x01npc".to_vec()),
    });

    assert_server_roundtrip(ServerPacket::MobSnapshot {
        mobs: vec![MobSyncEntry {
            id: 42,
            kind: 6,
            x: 10.5,
            y: 34.0,
            z: 10.5,
            yaw: 1.25,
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
            custom_name: Some("&6Shopkeeper".to_string()),
            flags: MOB_FLAG_NO_AI
                | MOB_FLAG_INVULNERABLE
                | MOB_FLAG_NAME_VISIBLE
                | MOB_FLAG_PERSISTENT
                | MOB_FLAG_HUMANOID_NPC,
            skin_hash: Some([0x7F; 32]),
        }],
    });

    // Reject non-finite HologramEntry coordinates on deserialize.
    let mut bad_holo = ServerPacket::HologramSync {
        ops: vec![HologramOp::Upsert(HologramEntry {
            id: 1,
            dimension: 0,
            x: f32::INFINITY,
            y: 10.0,
            z: 0.0,
            lines: vec!["bad".to_string()],
        })],
    }
    .serialize();
    let payload = extract_packets(&mut bad_holo).unwrap().pop().unwrap();
    assert!(ServerPacket::deserialize(&payload).is_err());

    assert_server_roundtrip(ServerPacket::PlayerEquipmentSync {
        player_id: 9,
        main_hand: BlockId::DiamondSword.to_u8(),
        offhand: BlockId::Torch.to_u8(),
        armor: [
            BlockId::DiamondHelmet.to_u8(),
            BlockId::IronChestplate.to_u8(),
            BlockId::GoldLeggings.to_u8(),
            BlockId::LeatherBoots.to_u8(),
        ],
    });
    assert_server_roundtrip(ServerPacket::WorldBorderSync {
        size: 128.0,
        center_x: -32.5,
        center_z: 64.0,
    });
    assert_server_roundtrip(ServerPacket::NametagConfigSync {
        nametag_distance: 64.0,
        show_player_health: true,
    });
    assert_server_roundtrip(ServerPacket::PlayerHealthSync {
        player_id: 4,
        health: 12.5,
        max_health: 20.0,
    });
    assert_server_roundtrip(ServerPacket::PlayerEatingSync {
        player_id: 4,
        food_block: 19,
    });
}

#[test]
fn test_handshake_legacy_v11_decodes_without_version_or_connection_type() {
    let mut pw = PacketWriter::new(0x01);
    pw.write_u32(PROTOCOL_VERSION);
    pw.write_string("LegacyPlayer");
    pw.write_string("vita");
    let mut framed = pw.finish();
    let packets = extract_packets(&mut framed).unwrap();
    assert_eq!(packets.len(), 1);
    assert_eq!(
        ClientPacket::deserialize(&packets[0]).unwrap(),
        ClientPacket::Handshake {
            protocol_version: PROTOCOL_VERSION,
            nickname: "LegacyPlayer".to_string(),
            platform: "vita".to_string(),
            client_version: String::new(),
            connection_type: String::new(),
        }
    );
}
