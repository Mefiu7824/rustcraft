//! Autorytatywne akcje nagród z księgi questów.
//! Mutuje nagrody ekwipunku i stan odebranych questów konkretnego gracza.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::{
    ServerPacket, WORLD_EVENT_BLOCK_MINED, WORLD_EVENT_MOB_KILLED,
};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::emit_inventory_sync;

impl ServerCore {
    pub(super) fn record_mined_block(
        &mut self,
        player_id: u32,
        dim: DimensionId,
        pos: IVec3,
        block: BlockId,
    ) {
        let progress = self.players.get_mut(&player_id).and_then(|player| {
            let before = player.quest_progress.clone();
            player.quest_progress.record_mined(block);
            (player.quest_progress != before).then(|| player.quest_progress.encode())
        });
        if let Some(data) = progress {
            self.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::QuestProgressSync { data },
            ));
        }
        self.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_BLOCK_MINED,
                dimension: dim.to_u8(),
                x: pos.x as f32 + 0.5,
                y: pos.y as f32 + 0.5,
                z: pos.z as f32 + 0.5,
                param: block.to_u8() as u32,
            },
        ));
    }

    pub(super) fn record_mob_killed(
        &mut self,
        player_id: u32,
        dim: DimensionId,
        kind: MobKind,
        pos: Vec3,
    ) {
        let mut unlocked_ach = false;
        let progress = self.players.get_mut(&player_id).and_then(|player| {
            if kind == MobKind::Spider
                && player
                    .achievement_progress
                    .unlock_direct(crate::features::player::AchievementId::Arachnophobia)
                    .is_some()
            {
                player.dirty.mark(super::replication::PlayerDirty::ACHIEVEMENTS);
                unlocked_ach = true;
            }
            let before = player.quest_progress.clone();
            player.quest_progress.record_mob_killed(kind);
            (player.quest_progress != before).then(|| player.quest_progress.encode())
        });
        let _ = unlocked_ach;
        if let Some(data) = progress {
            self.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::QuestProgressSync { data },
            ));
        }
        self.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::WorldEvent {
                event_kind: WORLD_EVENT_MOB_KILLED,
                dimension: dim.to_u8(),
                x: pos.x,
                y: pos.y,
                z: pos.z,
                param: kind as u32,
            },
        ));
    }

    pub fn handle_claim_quest_reward(
        &mut self,
        player_id: u32,
        quest_idx: u8,
    ) -> Result<(), &'static str> {
        if !self.config.enable_quests {
            return Err("Quests are disabled on this server");
        }
        let (inventory, quest_progress) = {
            let player = self.players.get(&player_id).ok_or("Unknown player")?;
            if player.is_dead {
                return Err("Dead players cannot claim quest rewards");
            }
            if !player.is_local {
                return Err("Quest rewards are disabled for remote players");
            }

            let mut inventory = player.inventory.clone();
            let mut quest_progress = player.quest_progress.clone();
            if !quest_progress.claim_reward(quest_idx as usize, &mut inventory) {
                return Err("Quest is not claimable or inventory is full");
            }
            (inventory, quest_progress)
        };

        let data = {
            let player = self.players.get_mut(&player_id).ok_or("Unknown player")?;
            player.inventory = inventory;
            player.quest_progress = quest_progress;
            player.quest_progress.encode()
        };
        self.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::QuestProgressSync { data },
        ));
        emit_inventory_sync(self, player_id);
        Ok(())
    }
}
