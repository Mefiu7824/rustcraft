//! Inventory slot manipulation: crafting return, auto-equip, stacking, mouse click/drag, consume/count.

use crate::features::blocks::BlockId;

use super::{Inventory, ItemStack};

impl Inventory {
    pub fn return_crafting_items(&mut self) -> Vec<ItemStack> {
        let mut to_return = Vec::new();
        for slot in &mut self.crafting_2x2 {
            if let Some(stack) = slot.take() {
                to_return.push(stack);
            }
        }
        for slot in &mut self.crafting_3x3 {
            if let Some(stack) = slot.take() {
                to_return.push(stack);
            }
        }
        if let Some(stack) = self.held_item.take() {
            to_return.push(stack);
        }

        let mut overflow = Vec::new();
        for stack in to_return {
            let rem = self.add_stack(stack);
            if rem > 0 {
                overflow.push(ItemStack::with_meta(
                    stack.block,
                    rem,
                    stack.durability,
                    stack.meta_id,
                ));
            }
        }
        overflow
    }

    fn try_auto_equip_slot(
        slot: &mut Option<ItemStack>,
        armor: &mut [Option<ItemStack>; 4],
        offhand: &mut Option<ItemStack>,
    ) -> bool {
        let Some(stack) = *slot else {
            return false;
        };
        if let Some(armor_slot) = stack.block.armor_slot() {
            let aidx = armor_slot as usize;
            let old = armor[aidx].take();
            armor[aidx] = slot.take();
            *slot = old;
            true
        } else if stack.block.is_shield() {
            let old = offhand.take();
            *offhand = slot.take();
            *slot = old;
            true
        } else {
            false
        }
    }

    fn try_equip_slot_if_empty(
        slot: &mut Option<ItemStack>,
        armor: &mut [Option<ItemStack>; 4],
        offhand: &mut Option<ItemStack>,
    ) -> bool {
        let Some(stack) = *slot else {
            return false;
        };
        if let Some(armor_slot) = stack.block.armor_slot() {
            let aidx = armor_slot as usize;
            if armor[aidx].is_none() {
                armor[aidx] = slot.take();
                return true;
            }
        } else if stack.block.is_shield() && offhand.is_none() {
            *offhand = slot.take();
            return true;
        }
        false
    }

    pub fn try_auto_equip_hotbar(&mut self, idx: usize) -> bool {
        Self::try_auto_equip_slot(&mut self.hotbar[idx], &mut self.armor, &mut self.offhand)
    }

    pub fn try_auto_equip_main(&mut self, idx: usize) -> bool {
        Self::try_auto_equip_slot(&mut self.main[idx], &mut self.armor, &mut self.offhand)
    }

    pub fn try_equip_hotbar_if_empty(&mut self, idx: usize) -> bool {
        Self::try_equip_slot_if_empty(&mut self.hotbar[idx], &mut self.armor, &mut self.offhand)
    }

    pub fn try_equip_main_if_empty(&mut self, idx: usize) -> bool {
        Self::try_equip_slot_if_empty(&mut self.main[idx], &mut self.armor, &mut self.offhand)
    }

    /// Clones a stack at full stack size (64 for stackables, 1 with max durability for tools/armor).
    pub fn clone_full_stack(stack: ItemStack) -> ItemStack {
        let max_dur = stack.block.max_durability();
        if max_dur > 0 {
            ItemStack::with_meta(
                stack.block,
                1,
                if stack.durability == 0 { max_dur } else { stack.durability },
                stack.meta_id,
            )
        } else {
            ItemStack::with_meta(stack.block, 64, 0, stack.meta_id)
        }
    }

    /// Attempts to consume 1 item of the specified type (and optional `meta_id`) from offhand, hotbar, or main inventory.
    pub fn consume_item_meta(&mut self, block: BlockId, meta_id: Option<u32>) -> bool {
        for slot in std::iter::once(&mut self.offhand)
            .chain(self.hotbar.iter_mut())
            .chain(self.main.iter_mut())
        {
            if let Some(stack) = slot {
                if stack.block == block && meta_id.is_none_or(|m| stack.meta_id == m) {
                    if stack.count > 1 {
                        stack.count -= 1;
                    } else {
                        *slot = None;
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Attempts to consume 1 item of the specified type from offhand, hotbar, or main inventory.
    pub fn consume_item(&mut self, block: BlockId) -> bool {
        self.consume_item_meta(block, None)
    }

    pub fn count_item_meta(&self, block: BlockId, meta_id: Option<u32>) -> u16 {
        self.hotbar
            .iter()
            .chain(self.main.iter())
            .chain(std::iter::once(&self.offhand))
            .filter_map(|slot| *slot)
            .filter(|stack| stack.block == block && meta_id.is_none_or(|m| stack.meta_id == m))
            .map(|stack| stack.count as u16)
            .sum()
    }

    pub fn count_item(&self, block: BlockId) -> u16 {
        self.count_item_meta(block, None)
    }

    pub fn handle_slot_left_click(slot: &mut Option<ItemStack>, held: &mut Option<ItemStack>) {
        match (slot.as_mut(), held.as_mut()) {
            (None, None) => {}
            (Some(_), None) => *held = slot.take(),
            (None, Some(_)) => *slot = held.take(),
            (Some(s), Some(h)) => {
                if s.block == h.block && s.meta_id == h.meta_id && s.block.max_durability() == 0 {
                    let space = 64 - s.count;
                    if h.count <= space {
                        s.count += h.count;
                        *held = None;
                    } else {
                        s.count = 64;
                        h.count -= space;
                    }
                } else {
                    std::mem::swap(slot, held);
                }
            }
        }
    }

    pub fn handle_slot_right_click(slot: &mut Option<ItemStack>, held: &mut Option<ItemStack>) {
        match (slot.as_mut(), held.as_mut()) {
            (None, None) => {}
            (Some(s), None) => {
                let take = (s.count + 1) / 2;
                let keep = s.count - take;
                *held = Some(ItemStack::with_meta(s.block, take, s.durability, s.meta_id));
                if keep == 0 {
                    *slot = None;
                } else {
                    s.count = keep;
                }
            }
            (None, Some(h)) => {
                *slot = Some(ItemStack::with_meta(h.block, 1, h.durability, h.meta_id));
                if h.count > 1 {
                    h.count -= 1;
                } else {
                    *held = None;
                }
            }
            (Some(s), Some(h)) => {
                if s.block == h.block
                    && s.meta_id == h.meta_id
                    && s.block.max_durability() == 0
                    && s.count < 64
                {
                    s.count += 1;
                    if h.count > 1 {
                        h.count -= 1;
                    } else {
                        *held = None;
                    }
                } else if s.block != h.block
                    || s.meta_id != h.meta_id
                    || s.block.max_durability() > 0
                {
                    std::mem::swap(slot, held);
                }
            }
        }
    }

    pub fn handle_slot_right_drag(slot: &mut Option<ItemStack>, held: &mut Option<ItemStack>) {
        if let Some(h) = held.as_mut() {
            if h.count > 0 {
                match slot.as_mut() {
                    None => {
                        *slot = Some(ItemStack::with_meta(h.block, 1, h.durability, h.meta_id));
                        if h.count > 1 {
                            h.count -= 1;
                        } else {
                            *held = None;
                        }
                    }
                    Some(s)
                        if s.block == h.block
                            && s.meta_id == h.meta_id
                            && s.block.max_durability() == 0
                            && s.count < 64 =>
                    {
                        s.count += 1;
                        if h.count > 1 {
                            h.count -= 1;
                        } else {
                            *held = None;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Adds an `ItemStack` to inventory, splitting damageable items (`max_durability > 0`) into 1-count slots with preserved durability and `meta_id`.
    pub fn add_stack(&mut self, stack: ItemStack) -> u8 {
        if stack.block == BlockId::Air || stack.count == 0 {
            return 0;
        }
        let max_dur = stack.block.max_durability();
        if max_dur > 0 {
            let mut rem = stack.count;
            let dur = stack.durability.clamp(1, max_dur);
            for slot in self.hotbar.iter_mut().chain(self.main.iter_mut()) {
                if slot.is_none() {
                    *slot = Some(ItemStack::with_meta(stack.block, 1, dur, stack.meta_id));
                    rem -= 1;
                    if rem == 0 {
                        return 0;
                    }
                }
            }
            return rem;
        }
        let mut count = stack.count;
        for slot in self.hotbar.iter_mut().chain(self.main.iter_mut()) {
            if let Some(existing) = slot {
                if existing.block == stack.block
                    && existing.meta_id == stack.meta_id
                    && existing.count < 64
                {
                    let space = 64 - existing.count;
                    if count <= space {
                        existing.count += count;
                        return 0;
                    }
                    existing.count = 64;
                    count -= space;
                }
            }
        }
        for slot in self.hotbar.iter_mut().chain(self.main.iter_mut()) {
            if slot.is_none() {
                let put = count.min(64);
                *slot = Some(ItemStack::with_meta(stack.block, put, 0, stack.meta_id));
                count -= put;
                if count == 0 {
                    return 0;
                }
            }
        }
        count
    }

    pub fn add_item(&mut self, block: BlockId, count: u8) -> u8 {
        self.add_stack(ItemStack::new(block, count))
    }

    /// Returns `true` if `hotbar + main` can hold the entire `stack` without any remainder.
    pub fn can_fit_stack(&self, stack: ItemStack) -> bool {
        if stack.block == BlockId::Air || stack.count == 0 {
            return true;
        }
        let slots = self.hotbar.iter().chain(self.main.iter());
        if stack.block.max_durability() > 0 {
            let empty_slots = slots.filter(|s| s.is_none()).count();
            return empty_slots >= stack.count as usize;
        }
        let mut capacity: u16 = 0;
        for slot in slots {
            match slot {
                None => capacity += 64,
                Some(existing)
                    if existing.block == stack.block
                        && existing.meta_id == stack.meta_id
                        && existing.count < 64 =>
                {
                    capacity += (64 - existing.count) as u16;
                }
                _ => {}
            }
            if capacity >= stack.count as u16 {
                return true;
            }
        }
        false
    }

    /// Returns `true` if the inventory can accept at least 1 item of `block`.
    pub fn can_accept(&self, block: BlockId) -> bool {
        if block == BlockId::Air {
            return false;
        }
        let max_stack: u8 = if block.max_durability() > 0 { 1 } else { 64 };
        for slot in self.hotbar.iter().chain(self.main.iter()) {
            match slot {
                None => return true,
                Some(existing)
                    if max_stack > 1
                        && existing.block == block
                        && existing.meta_id == 0
                        && existing.count < max_stack =>
                {
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}
