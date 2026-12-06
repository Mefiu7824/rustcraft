//! Obsługa ekranów kontenerów w `RustCraftApp`: ekwipunek, skrzynia, piec i handel z osadnikiem.

mod chest_furnace;
pub(crate) mod inventory;
mod villager;

use crate::app::RustCraftApp;
use crate::features::player::ItemStack;

impl RustCraftApp {
    /// Wyrzuca cały stos (`drop_all = true`, LPM) lub 1 sztukę (`drop_all = false`, PPM) trzymaną na kursorze.
    pub(super) fn drop_held_cursor_item(&mut self, drop_all: bool, sync_inventory_layout: bool) {
        let Some(held) = self.player.inventory.held_item else {
            return;
        };
        if sync_inventory_layout {
            // DLACZEGO: serwer sprawdza zachowanie wielozbioru (hotbar+main+armor+offhand+cursor)
            // i nie przechowuje lokalnej siatki craftingu; odkładamy ją do plecaka przed synchronizacją kursora.
            let mut grid_stacks = Vec::new();
            for slot in self
                .player
                .inventory
                .crafting_2x2
                .iter_mut()
                .chain(self.player.inventory.crafting_3x3.iter_mut())
            {
                if let Some(st) = slot.take() {
                    grid_stacks.push(st);
                }
            }
            for st in grid_stacks {
                let rem = self.player.inventory.add_stack(st);
                if rem > 0 {
                    // Jeśli ekwipunek pełny, odkładamy resztę z powrotem w pierwsze wolne pole craftingu.
                    let target = self
                        .player
                        .inventory
                        .crafting_2x2
                        .iter_mut()
                        .chain(self.player.inventory.crafting_3x3.iter_mut())
                        .find(|s| s.is_none());
                    if let Some(slot) = target {
                        *slot = Some(ItemStack::with_meta(st.block, rem, st.durability, st.meta_id));
                    }
                }
            }
            self.send_session_inventory_layout();
        }

        let drop_count = if drop_all { held.count } else { 1 };
        if held.count > drop_count {
            self.player.inventory.held_item = Some(ItemStack::with_meta(
                held.block,
                held.count - drop_count,
                held.durability,
                held.meta_id,
            ));
        } else {
            self.player.inventory.held_item = None;
        }

        let forward = self.camera.forward().normalized();
        let drop_pos = self.camera.position + forward * 0.5;
        let drop_vel = forward * 5.0;
        let active_dim = self.world.active_dimension.to_u8();
        crate::log_info!(
            "INVENTORY",
            "Player dropped {}x {:?} outside container UI",
            drop_count,
            held.block
        );
        self.send_session_drop_item(
            active_dim,
            drop_pos,
            drop_vel,
            held.block.to_u8(),
            drop_count,
        );
        self.audio
            .play_sound(crate::audio::SoundId::ItemPop, 0.75, 0.95);
    }
}

