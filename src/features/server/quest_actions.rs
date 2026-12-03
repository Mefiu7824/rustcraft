//! Autorytatywne akcje nagród z księgi questów.
//! Mutuje nagrody ekwipunku i stan odebranych questów konkretnego gracza.

use crate::features::net::protocol::ServerPacket;

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::emit_inventory_sync;

impl ServerCore {
    pub fn handle_claim_quest_reward(
        &mut self,
        player_id: u32,
        quest_idx: u8,
    ) -> Result<(), &'static str> {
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
