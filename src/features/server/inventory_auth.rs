//! Autorytatywny ekwipunek `ServerPlayer`, crafting, transakcje kontenerów oraz zasada zachowania masy przedmiotów.

use std::collections::HashMap;

use crate::features::blocks::BlockId;
use crate::features::net::protocol::{InventorySnapshot, PlayerData, PlayerItemStack};
use crate::features::player::{Inventory, ItemStack, SavedPlayerData};

use super::core::{ServerCore, ServerPlayer};

fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

pub(super) fn stack_to_net(stack: Option<ItemStack>) -> Option<PlayerItemStack> {
    stack.map(|s| PlayerItemStack {
        block: s.block.to_u8(),
        count: s.count,
        durability: s.durability,
        meta_id: s.meta_id,
    })
}

pub(super) fn stack_from_net(stack: Option<PlayerItemStack>) -> Option<ItemStack> {
    stack.and_then(|s| {
        let block = BlockId::from_u8(s.block);
        if block == BlockId::Air || s.count == 0 {
            return None;
        }
        let max_dur = block.max_durability();
        let (count, durability) = if max_dur > 0 {
            (1, s.durability.clamp(1, max_dur))
        } else {
            (s.count.min(64), 0)
        };
        Some(ItemStack::with_meta(block, count, durability, s.meta_id))
    })
}

pub(super) fn snapshot_from_server_player(p: &ServerPlayer) -> InventorySnapshot {
    InventorySnapshot {
        selected_hotbar_slot: p.selected_hotbar_slot.min(9),
        hotbar: p.inventory.hotbar.map(stack_to_net),
        main: p.inventory.main.map(stack_to_net),
        armor: p.inventory.armor.map(stack_to_net),
        offhand: stack_to_net(p.inventory.offhand),
        cursor: stack_to_net(p.cursor_item),
    }
}

pub(super) fn emit_inventory_sync(core: &mut ServerCore, id: u32) {
    core.mark_player_dirty(id, super::replication::PlayerDirty::INVENTORY);
}

/// Dodaje przedmioty do serwerowego ekwipunku z poszanowaniem limitu 1/slot dla narzędzi/zbroi i `meta_id`.
pub(super) fn add_server_item(
    inv: &mut Inventory,
    block: BlockId,
    count: u8,
    durability: u16,
) -> u8 {
    add_server_item_meta(inv, block, count, durability, 0)
}

/// Dodaje przedmioty z opcjonalnym `meta_id` (nie scala przedmiotów o różnym `meta_id`).
pub(super) fn add_server_item_meta(
    inv: &mut Inventory,
    block: BlockId,
    mut count: u8,
    durability: u16,
    meta_id: u32,
) -> u8 {
    if block == BlockId::Air || count == 0 {
        return count;
    }
    let max_dur = block.max_durability();
    if max_dur > 0 {
        let dur = if durability == 0 { max_dur } else { durability.min(max_dur) };
        while count > 0 {
            let Some(empty) = inv.hotbar.iter_mut().chain(inv.main.iter_mut()).find(|s| s.is_none()) else {
                break;
            };
            *empty = Some(ItemStack::with_meta(block, 1, dur, meta_id));
            count -= 1;
        }
        return count;
    }
    for slot in inv.hotbar.iter_mut().chain(inv.main.iter_mut()) {
        if let Some(st) = slot {
            if st.block == block && st.meta_id == meta_id && st.count < 64 {
                let space = 64 - st.count;
                if count <= space {
                    st.count += count;
                    return 0;
                }
                st.count = 64;
                count -= space;
            }
        }
    }
    for slot in inv.hotbar.iter_mut().chain(inv.main.iter_mut()) {
        if slot.is_none() {
            let put = count.min(64);
            *slot = Some(ItemStack::with_meta(block, put, 0, meta_id));
            count -= put;
            if count == 0 {
                return 0;
            }
        }
    }
    count
}

pub(super) fn damage_held_tool(core: &mut ServerCore, id: u32, amount: u16) -> bool {
    let Some(p) = core.players.get_mut(&id) else {
        return false;
    };
    if !matches!(p.gamemode, 0 | 2) {
        return false;
    }
    let slot = (p.selected_hotbar_slot as usize).min(9);
    let mut changed = false;
    if let Some(st) = &mut p.inventory.hotbar[slot] {
        if st.block.is_damageable() {
            changed = true;
            if st.damage(amount) {
                p.inventory.hotbar[slot] = None;
            }
        }
    }
    if changed {
        emit_inventory_sync(core, id);
    }
    changed
}

pub(super) fn consume_prefer_selected(core: &mut ServerCore, id: u32, block: BlockId) -> bool {
    let Some(p) = core.players.get_mut(&id) else {
        return false;
    };
    let slot = (p.selected_hotbar_slot as usize).min(9);
    if let Some(st) = &mut p.inventory.hotbar[slot] {
        if st.block == block {
            if st.count > 1 {
                st.count -= 1;
            } else {
                p.inventory.hotbar[slot] = None;
            }
            return true;
        }
    }
    if let Some(st) = &mut p.inventory.offhand {
        if st.block == block {
            if st.count > 1 {
                st.count -= 1;
            } else {
                p.inventory.offhand = None;
            }
            return true;
        }
    }
    p.inventory.consume_item(block)
}

pub(super) fn multiset_signature<'a>(
    items: impl Iterator<Item = &'a Option<ItemStack>>,
) -> (HashMap<(BlockId, u32), u32>, HashMap<(BlockId, u16, u32), u32>) {
    let mut stackables: HashMap<(BlockId, u32), u32> = HashMap::new();
    let mut damageables: HashMap<(BlockId, u16, u32), u32> = HashMap::new();
    for st in items.flatten() {
        if st.block == BlockId::Air || st.count == 0 {
            continue;
        }
        if st.block.max_durability() > 0 {
            *damageables
                .entry((st.block, st.durability, st.meta_id))
                .or_insert(0) += st.count as u32;
        } else {
            *stackables.entry((st.block, st.meta_id)).or_insert(0) += st.count as u32;
        }
    }
    (stackables, damageables)
}

pub(super) fn valid_armor_slots(armor: &[Option<ItemStack>; 4]) -> bool {
    armor.iter().enumerate().all(|(idx, slot)| {
        slot.is_none_or(|st| st.block.armor_slot().is_some_and(|a| a as usize == idx))
    })
}

impl ServerCore {
    pub fn player_inventory_snapshot(&self, id: u32) -> Option<InventorySnapshot> {
        self.players.get(&id).map(snapshot_from_server_player)
    }

    pub fn hydrate_player_inventory_from_snapshot(&mut self, id: u32, inv: &InventorySnapshot) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        p.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
        p.inventory.hotbar = inv.hotbar.map(stack_from_net);
        p.inventory.main = inv.main.map(stack_from_net);
        p.inventory.armor = inv.armor.map(stack_from_net);
        p.inventory.offhand = stack_from_net(inv.offhand);
        p.cursor_item = stack_from_net(inv.cursor);
    }

    pub fn hydrate_player_inventory_from_data(&mut self, id: u32, data: &PlayerData) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        p.selected_hotbar_slot = data.selected_hotbar_slot.min(9);
        p.inventory.hotbar = data.hotbar.map(stack_from_net);
        p.inventory.main = data.main.map(stack_from_net);
        p.inventory.armor = data.armor.map(stack_from_net);
        p.inventory.offhand = stack_from_net(data.offhand);
        p.cursor_item = None;
    }

    pub fn hydrate_player_vitals_from_data(&mut self, id: u32, data: &PlayerData) {
        self.set_player_vitals(
            id,
            data.health,
            data.max_health,
            data.hunger,
            data.max_hunger,
            data.saturation,
            data.exhaustion,
            data.air,
        );
    }

    pub fn hydrate_player_vitals_from_saved(&mut self, id: u32, data: &SavedPlayerData) {
        self.set_player_vitals(
            id,
            data.health,
            data.max_health,
            data.hunger,
            data.max_hunger,
            data.saturation,
            data.exhaustion,
            data.air,
        );
    }

    fn set_player_vitals(
        &mut self,
        id: u32,
        health: f32,
        max_health: f32,
        hunger: f32,
        max_hunger: f32,
        saturation: f32,
        exhaustion: f32,
        air: f32,
    ) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        p.max_health = finite_clamp(max_health, 1.0, 40.0, 20.0);
        p.max_hunger = finite_clamp(max_hunger, 1.0, 20.0, 20.0);
        p.health = finite_clamp(health, 0.0, p.max_health, p.max_health);
        p.hunger = finite_clamp(hunger, 0.0, p.max_hunger, p.max_hunger);
        p.saturation = finite_clamp(saturation, 0.0, p.hunger, 5.0);
        p.exhaustion = finite_clamp(exhaustion, 0.0, 4.0, 0.0);
        p.max_air = 20.0;
        p.air = finite_clamp(air, 0.0, p.max_air, p.max_air);
    }

    pub fn write_server_inventory_into_player_data(&self, id: u32, data: &mut PlayerData) {
        let Some(p) = self.players.get(&id) else {
            return;
        };
        data.health = p.health;
        data.max_health = p.max_health;
        data.hunger = p.hunger;
        data.max_hunger = p.max_hunger;
        data.saturation = p.saturation;
        data.exhaustion = p.exhaustion;
        data.air = p.air;
        data.spawn_point = p.spawn_point;
        data.selected_hotbar_slot = p.selected_hotbar_slot.min(9);
        data.hotbar = p.inventory.hotbar.map(stack_to_net);
        data.main = p.inventory.main.map(stack_to_net);
        data.armor = p.inventory.armor.map(stack_to_net);
        data.offhand = stack_to_net(p.inventory.offhand);
    }

    pub fn handle_select_hotbar_slot(&mut self, id: u32, slot: u8) {
        if let Some(p) = self.players.get_mut(&id) {
            p.selected_hotbar_slot = slot.min(9);
            p.mining_state = None;
        }

    }

    /// Przyjmuje przesunięcie slotów przez klienta wyłącznie jeśli wielozbiór przedmiotów się nie zmienił.
    pub fn apply_client_inventory_rearrange(&mut self, id: u32, inv: &InventorySnapshot) -> bool {
        let Some(p) = self.players.get_mut(&id) else {
            return false;
        };
        p.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
        let new_hotbar = inv.hotbar.map(stack_from_net);
        let new_main = inv.main.map(stack_from_net);
        let new_armor = inv.armor.map(stack_from_net);
        let new_offhand = stack_from_net(inv.offhand);
        let new_cursor = stack_from_net(inv.cursor);

        if p.gamemode == 1 {
            p.inventory.hotbar = new_hotbar;
            p.inventory.main = new_main;
            p.inventory.armor = new_armor;
            p.inventory.offhand = new_offhand;
            p.cursor_item = new_cursor;
            return true;
        }

        if !valid_armor_slots(&new_armor) {
            crate::server_warn!(
                "[DESYNC] Player '{}' (ID {}) inventory rearrange rejected (invalid armor slot); resyncing inventory",
                p.nickname,
                id
            );
            emit_inventory_sync(self, id);
            return false;
        }
        let before = multiset_signature(
            p.inventory
                .hotbar
                .iter()
                .chain(p.inventory.main.iter())
                .chain(p.inventory.armor.iter())
                .chain(std::iter::once(&p.inventory.offhand))
                .chain(std::iter::once(&p.cursor_item)),
        );
        let after = multiset_signature(
            new_hotbar
                .iter()
                .chain(new_main.iter())
                .chain(new_armor.iter())
                .chain(std::iter::once(&new_offhand))
                .chain(std::iter::once(&new_cursor)),
        );
        if before == after {
            let cursor_cleared = p.cursor_item.is_some() && new_cursor.is_none();
            p.inventory.hotbar = new_hotbar;
            p.inventory.main = new_main;
            p.inventory.armor = new_armor;
            p.inventory.offhand = new_offhand;
            p.cursor_item = new_cursor;
            if cursor_cleared {
                emit_inventory_sync(self, id);
            }
            true
        } else {
            crate::server_warn!(
                "[DESYNC] Player '{}' (ID {}) inventory rearrange rejected (item conservation mismatch); resyncing inventory",
                p.nickname,
                id
            );
            emit_inventory_sync(self, id);
            false
        }
    }

    pub fn apply_client_inventory_layout(&mut self, id: u32, data: &PlayerData) -> bool {
        let inv = InventorySnapshot {
            selected_hotbar_slot: data.selected_hotbar_slot,
            hotbar: data.hotbar,
            main: data.main,
            armor: data.armor,
            offhand: data.offhand,
            cursor: None,
        };
        self.apply_client_inventory_rearrange(id, &inv)
    }
}
