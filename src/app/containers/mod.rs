//! Obsługa ekranów kontenerów w `RustCraftApp`: ekwipunek, skrzynia, piec i handel z osadnikiem.

mod chest_furnace;
pub(crate) mod gestures;
pub(crate) mod inventory;
mod villager;

pub use gestures::ContainerGestureState;

use crate::app::RustCraftApp;
use crate::features::player::ItemStack;

impl RustCraftApp {
    /// Wysyła snapshot ekwipunku do serwera z zachowaniem zawartości lokalnych siatek craftingu:
    /// na klonie `Inventory` składa przedmioty z `crafting_2x2`/`crafting_3x3` do `main`/`hotbar`,
    /// nie dotykając lokalnej siatki gracza ani `held_item`.
    pub(super) fn send_session_inventory_layout_preserving_grid(&mut self) {
        let mut inv = self.player.inventory.clone();
        let grid_items: Vec<ItemStack> = inv
            .crafting_2x2
            .iter_mut()
            .chain(inv.crafting_3x3.iter_mut())
            .filter_map(|s| s.take())
            .collect();
        for st in grid_items {
            let rem = gestures::insert_stack_into_slice(&mut inv.main, st);
            if rem > 0 {
                let _ = gestures::insert_stack_into_slice(
                    &mut inv.hotbar,
                    ItemStack::with_meta(st.block, rem, st.durability, st.meta_id),
                );
            }
        }
        let snap = Self::snapshot_from_inventory(&inv, self.player.selected_hotbar_slot);
        self.send_session_inventory_snapshot(snap);
    }

    /// Wyrzuca cały stos (`drop_all = true`, LPM) lub 1 sztukę (`drop_all = false`, PPM) trzymaną na kursorze.
    pub(super) fn drop_held_cursor_item(&mut self, drop_all: bool, sync_inventory_layout: bool) {
        let Some(held) = self.player.inventory.held_item else {
            return;
        };
        if sync_inventory_layout {
            // DLACZEGO: serwer sprawdza zachowanie wielozbioru (hotbar+main+armor+offhand+cursor)
            // i nie przechowuje lokalnej siatki craftingu; składamy jej kopię do snapshotu bez czyszczenia UI.
            self.send_session_inventory_layout_preserving_grid();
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

