//! Pure UI-agnostic inventory gesture primitives: slot drags, double-click timing, and stack gathering.

use crate::features::blocks::BlockId;

use super::{Inventory, ItemStack};

/// Maximum interval between two clicks (seconds) to trigger a double-click gesture.
pub const DOUBLE_CLICK_WINDOW_SECS: f64 = 0.35;

/// Active mouse drag mode across container slots.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DragKind {
    LeftSplit,
    RightSingle,
    MiddleClone,
}

fn can_accept_stack_split(slot: Option<ItemStack>, held: ItemStack) -> bool {
    if held.block.is_damageable() || held.count == 0 {
        return false;
    }
    match slot {
        None => true,
        Some(s) => s.block == held.block && s.meta_id == held.meta_id && s.count < 64,
    }
}

/// Tracks active drag-distribution across visited container slots.
#[derive(Clone, Debug)]
pub struct SlotDragState<K: Copy + PartialEq> {
    kind: Option<DragKind>,
    initial_held: Option<ItemStack>,
    visited: Vec<(K, Option<ItemStack>)>,
}

impl<K: Copy + PartialEq> Default for SlotDragState<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + PartialEq> SlotDragState<K> {
    pub fn new() -> Self {
        Self {
            kind: None,
            initial_held: None,
            visited: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.kind.is_some()
    }

    pub fn kind(&self) -> Option<DragKind> {
        self.kind
    }

    pub fn visited_len(&self) -> usize {
        self.visited.len()
    }

    pub fn clear(&mut self) {
        self.kind = None;
        self.initial_held = None;
        self.visited.clear();
    }

    /// Starts a Minecraft-style left-button equal split drag if `held` has >1 stackable items
    /// and the initial hovered slot can accept that stack.
    pub fn begin_left_split(
        &mut self,
        held: ItemStack,
        key: K,
        current_slot: Option<ItemStack>,
    ) -> bool {
        if held.block.is_damageable() || held.count <= 1 || !can_accept_stack_split(current_slot, held)
        {
            return false;
        }
        self.kind = Some(DragKind::LeftSplit);
        self.initial_held = Some(held);
        self.visited.clear();
        self.visited.push((key, current_slot));
        true
    }

    /// Extends an active `LeftSplit` drag onto `key`, restoring prior visited slots and
    /// redistributing `initial_held` equally across all visited slots live.
    pub fn step_left_split<S: ?Sized>(
        &mut self,
        key: K,
        held: &mut Option<ItemStack>,
        ctx: &mut S,
        slot_mut: fn(&mut S, K) -> Option<&mut Option<ItemStack>>,
    ) -> bool {
        if self.kind != Some(DragKind::LeftSplit) {
            return false;
        }
        if self.visited.iter().any(|(k, _)| *k == key) {
            return false;
        }
        let Some(init) = self.initial_held else {
            return false;
        };
        if self.visited.len() >= init.count as usize {
            return false;
        }
        {
            let Some(slot_ref) = slot_mut(ctx, key) else {
                return false;
            };
            if !can_accept_stack_split(*slot_ref, init) {
                return false;
            }
            self.visited.push((key, *slot_ref));
        }

        // DLACZEGO: Przywracamy stan bazowy odwiedzonych slotów sprzed dragu przed ponownym podziałem,
        // żeby każda nowo najechana komórka równo korygowała liczbę sztuk per slot na żywo.
        for &(k, orig) in &self.visited {
            if let Some(slot_ref) = slot_mut(ctx, k) {
                *slot_ref = orig;
            }
        }

        let per_slot = init.count / self.visited.len() as u8;
        let mut remaining = init.count;
        for &(k, orig) in &self.visited {
            let Some(slot_ref) = slot_mut(ctx, k) else {
                continue;
            };
            let existing = orig.map_or(0, |s| s.count);
            let add = per_slot.min(64u8.saturating_sub(existing));
            if add > 0 {
                *slot_ref = Some(ItemStack::with_meta(
                    init.block,
                    existing + add,
                    init.durability,
                    init.meta_id,
                ));
                remaining -= add;
            }
        }
        *held = (remaining > 0).then_some(ItemStack::with_meta(
            init.block,
            remaining,
            init.durability,
            init.meta_id,
        ));
        true
    }

    /// Ends a `LeftSplit` drag. Returns `Some(first_key)` if only 1 slot was touched (single click).
    pub fn finish_left_split(&mut self) -> Option<K> {
        let single = if self.kind == Some(DragKind::LeftSplit) && self.visited.len() == 1 {
            Some(self.visited[0].0)
        } else {
            None
        };
        self.clear();
        single
    }

    /// Drops 1 item onto `slot` during a right-button drag if not already visited.
    pub fn step_right_single(
        &mut self,
        key: K,
        slot: &mut Option<ItemStack>,
        held: &mut Option<ItemStack>,
    ) -> bool {
        if self.kind.is_none() {
            self.kind = Some(DragKind::RightSingle);
            self.visited.clear();
        }
        if self.kind != Some(DragKind::RightSingle) || self.visited.iter().any(|(k, _)| *k == key) {
            return false;
        }
        let orig = *slot;
        let prev_held = *held;
        self.visited.push((key, orig));
        Inventory::handle_slot_right_drag(slot, held);
        *slot != orig || *held != prev_held
    }

    /// Places a cloned full stack into an empty slot during a Creative middle-button drag.
    pub fn step_middle_clone(
        &mut self,
        key: K,
        slot: &mut Option<ItemStack>,
        held: ItemStack,
    ) -> bool {
        if self.kind.is_none() {
            self.kind = Some(DragKind::MiddleClone);
            self.visited.clear();
        }
        if self.kind != Some(DragKind::MiddleClone) || self.visited.iter().any(|(k, _)| *k == key) {
            return false;
        }
        let orig = *slot;
        self.visited.push((key, orig));
        if slot.is_none() {
            *slot = Some(Inventory::clone_full_stack(held));
            true
        } else {
            false
        }
    }
}

/// Tracks timing of LPM double-click gather and Shift+LPM double-click bulk transfer.
#[derive(Clone, Debug)]
pub struct DoubleClickTracker<K: Copy + PartialEq> {
    last_left: Option<(f64, K)>,
    last_shift: Option<(f64, K, BlockId, u32, u8)>,
}

impl<K: Copy + PartialEq> Default for DoubleClickTracker<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + PartialEq> DoubleClickTracker<K> {
    pub fn new() -> Self {
        Self {
            last_left: None,
            last_shift: None,
        }
    }

    pub fn check_and_record_left(&mut self, now: f64, key: K) -> bool {
        if let Some((prev_t, prev_key)) = self.last_left {
            if prev_key == key && (now - prev_t) <= DOUBLE_CLICK_WINDOW_SECS {
                self.last_left = None;
                return true;
            }
        }
        self.last_left = Some((now, key));
        false
    }

    pub fn check_shift_double(&mut self, now: f64, key: K) -> Option<(BlockId, u32, u8)> {
        if let Some((prev_t, prev_key, block, meta_id, region)) = self.last_shift {
            if prev_key == key && (now - prev_t) <= DOUBLE_CLICK_WINDOW_SECS {
                self.last_shift = None;
                return Some((block, meta_id, region));
            }
        }
        None
    }

    pub fn record_shift(
        &mut self,
        now: f64,
        key: K,
        block: BlockId,
        meta_id: u32,
        region: u8,
    ) {
        self.last_shift = Some((now, key, block, meta_id, region));
    }

    pub fn clear(&mut self) {
        self.last_left = None;
        self.last_shift = None;
    }
}

/// Gathers matching items across `slots` into `held` up to a full 64-stack, preferring partial stacks first.
pub fn gather_matching_into_held(
    held: &mut Option<ItemStack>,
    slots: &mut [&mut Option<ItemStack>],
) -> bool {
    let Some(h) = held.as_mut() else {
        return false;
    };
    if h.block == BlockId::Air || h.block.is_damageable() || h.count >= 64 {
        return false;
    }
    let target_block = h.block;
    let target_meta = h.meta_id;
    let mut moved = false;

    for pass_full in [false, true] {
        for slot in slots.iter_mut() {
            if h.count >= 64 {
                break;
            }
            let Some(s) = slot.as_mut() else {
                continue;
            };
            if s.block != target_block || s.meta_id != target_meta {
                continue;
            }
            let is_full = s.count >= 64;
            if is_full != pass_full {
                continue;
            }
            let take = s.count.min(64 - h.count);
            if take == 0 {
                continue;
            }
            h.count += take;
            moved = true;
            if s.count > take {
                s.count -= take;
            } else {
                **slot = None;
            }
        }
    }
    moved
}
