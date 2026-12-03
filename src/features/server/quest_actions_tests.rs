//! Testy autorytatywnego i jednokrotnego odbioru nagród questowych.

use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::player::QuestProgress;

use super::{
    OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
};

fn test_core() -> ServerCore {
    ServerCore::new(
        ServerCoreConfig {
            level_seed: 123,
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
            level_name: "quest-test".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
        },
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn completed_first_quest() -> QuestProgress {
    let mut progress = QuestProgress::default();
    for _ in 0..8 {
        progress.record_mined(BlockId::Wood);
    }
    progress
}

#[test]
fn local_claim_grants_reward_once_and_syncs_progress() {
    let mut core = test_core();
    core.add_player(1, "Local".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    let player = core.players.get_mut(&1).unwrap();
    player.is_local = true;
    player.quest_progress = completed_first_quest();

    core.handle_claim_quest_reward(1, 0)
        .expect("completed quest should be claimable");
    let player = &core.players[&1];
    assert!(player.quest_progress.is_claimed(0));
    assert!(player
        .inventory
        .hotbar
        .iter()
        .chain(player.inventory.main.iter())
        .flatten()
        .any(|stack| stack.block == BlockId::Planks && stack.count >= 8));
    assert!(core.drain_outgoing().iter().any(|out| matches!(
        out,
        ServerOutgoing::ToPlayer(
            1,
            ServerPacket::QuestProgressSync { data }
        ) if QuestProgress::decode(data).is_ok_and(|progress| progress.is_claimed(0))
    )));

    assert!(core.handle_claim_quest_reward(1, 0).is_err());
}

#[test]
fn remote_players_cannot_claim_local_quest_rewards() {
    let mut core = test_core();
    core.add_player(2, "Remote".into(), Some(0), false, (8.5, 50.0, 8.5), 0);
    core.players.get_mut(&2).unwrap().quest_progress = completed_first_quest();

    assert!(core.handle_claim_quest_reward(2, 0).is_err());
    assert!(!core.players[&2].quest_progress.is_claimed(0));
    assert!(core.players[&2]
        .inventory
        .hotbar
        .iter()
        .all(Option::is_none));
}
