//! Unit tests for `Inventory` stacking, slot click/drag semantics, crafting return, and durability.

use crate::features::blocks::BlockId;

use super::{Inventory, ItemStack};

#[test]
fn test_inventory_add_and_stack() {
    let mut inv = Inventory::new();
    assert_eq!(inv.add_item(BlockId::Dirt, 30), 0);
    assert_eq!(inv.hotbar[0], Some(ItemStack::new(BlockId::Dirt, 30)));

    assert_eq!(inv.add_item(BlockId::Dirt, 40), 0);
    assert_eq!(inv.hotbar[0], Some(ItemStack::new(BlockId::Dirt, 64)));
    assert_eq!(inv.hotbar[1], Some(ItemStack::new(BlockId::Dirt, 6)));
}

#[test]
fn test_slot_left_click_swap_and_stack() {
    let mut slot = Some(ItemStack::new(BlockId::Stone, 10));
    let mut held = Some(ItemStack::new(BlockId::Stone, 20));

    Inventory::handle_slot_left_click(&mut slot, &mut held);
    assert_eq!(slot, Some(ItemStack::new(BlockId::Stone, 30)));
    assert_eq!(held, None);

    Inventory::handle_slot_left_click(&mut slot, &mut held);
    assert_eq!(slot, None);
    assert_eq!(held, Some(ItemStack::new(BlockId::Stone, 30)));
}

#[test]
fn test_slot_right_click_split_and_drop_one() {
    let mut slot = Some(ItemStack::new(BlockId::Wood, 10));
    let mut held = None;

    Inventory::handle_slot_right_click(&mut slot, &mut held);
    assert_eq!(slot, Some(ItemStack::new(BlockId::Wood, 5)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Wood, 5)));

    let mut empty_slot = None;
    Inventory::handle_slot_right_click(&mut empty_slot, &mut held);
    assert_eq!(empty_slot, Some(ItemStack::new(BlockId::Wood, 1)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Wood, 4)));
}

#[test]
fn test_return_crafting_items() {
    let mut inv = Inventory::new();
    inv.crafting_2x2[0] = Some(ItemStack::new(BlockId::Wood, 2));
    inv.crafting_3x3[4] = Some(ItemStack::new(BlockId::Stick, 5));
    inv.held_item = Some(ItemStack::new(BlockId::IronPickaxe, 1));

    inv.return_crafting_items();
    assert!(inv.crafting_2x2.iter().all(|s| s.is_none()));
    assert!(inv.crafting_3x3.iter().all(|s| s.is_none()));
    assert!(inv.held_item.is_none());
    assert_eq!(inv.hotbar[0], Some(ItemStack::new(BlockId::Wood, 2)));
    assert_eq!(inv.hotbar[1], Some(ItemStack::new(BlockId::Stick, 5)));
    assert_eq!(inv.hotbar[2], Some(ItemStack::new(BlockId::IronPickaxe, 1)));
}

#[test]
fn count_item_includes_hotbar_main_and_offhand() {
    let mut inventory = Inventory::new();
    inventory.hotbar[0] = Some(ItemStack::new(BlockId::Wood, 2));
    inventory.main[0] = Some(ItemStack::new(BlockId::Wood, 3));
    inventory.offhand = Some(ItemStack::new(BlockId::Wood, 1));

    assert_eq!(inventory.count_item(BlockId::Wood), 6);
    assert_eq!(inventory.count_item(BlockId::Stone), 0);
}

#[test]
fn test_slot_right_drag_distribution() {
    let mut held = Some(ItemStack::new(BlockId::Planks, 4));
    let mut slot1 = None;
    let mut slot2 = None;
    let mut slot3 = Some(ItemStack::new(BlockId::Planks, 2));
    let mut slot4 = Some(ItemStack::new(BlockId::Stone, 5));

    Inventory::handle_slot_right_drag(&mut slot1, &mut held);
    assert_eq!(slot1, Some(ItemStack::new(BlockId::Planks, 1)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Planks, 3)));

    Inventory::handle_slot_right_drag(&mut slot2, &mut held);
    assert_eq!(slot2, Some(ItemStack::new(BlockId::Planks, 1)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Planks, 2)));

    Inventory::handle_slot_right_drag(&mut slot3, &mut held);
    assert_eq!(slot3, Some(ItemStack::new(BlockId::Planks, 3)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Planks, 1)));

    Inventory::handle_slot_right_drag(&mut slot4, &mut held);
    assert_eq!(slot4, Some(ItemStack::new(BlockId::Stone, 5)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Planks, 1)));
}

#[test]
fn test_item_stack_durability_and_wear() {
    let mut pick = ItemStack::new(BlockId::DiamondPickaxe, 1);
    assert_eq!(pick.durability, 1561);
    assert!(pick.block.is_damageable());
    assert_eq!(pick.durability_ratio(), 1.0);

    assert!(!pick.damage(10));
    assert_eq!(pick.durability, 1551);

    assert!(pick.damage(1551));
    assert_eq!(pick.durability, 0);

    let helm = ItemStack::new(BlockId::DiamondHelmet, 1);
    assert_eq!(helm.durability, 363);
    assert_eq!(BlockId::DiamondChestplate.max_durability(), 528);
    assert_eq!(BlockId::DiamondLeggings.max_durability(), 495);
    assert_eq!(BlockId::DiamondBoots.max_durability(), 429);
}

#[test]
fn test_left_split_drag_distribution_and_single_release_fallback() {
    use super::{DragKind, SlotDragState};

    let mut slots = [
        None,
        None,
        Some(ItemStack::new(BlockId::Planks, 60)),
        Some(ItemStack::new(BlockId::Dirt, 5)),
    ];
    let mut held = Some(ItemStack::new(BlockId::Planks, 10));
    let mut drag = SlotDragState::new();

    fn get_slot(arr: &mut [Option<ItemStack>], i: usize) -> Option<&mut Option<ItemStack>> {
        arr.get_mut(i)
    }
    assert!(drag.begin_left_split(held.unwrap(), 0usize, slots[0]));
    assert_eq!(drag.kind(), Some(DragKind::LeftSplit));

    // Visiting incompatible slot does nothing.
    assert!(!drag.step_left_split(3, &mut held, &mut slots[..], get_slot));

    // 2nd slot -> 10 / 2 = 5 each, 0 remaining.
    assert!(drag.step_left_split(1, &mut held, &mut slots[..], get_slot));
    assert_eq!(slots[0], Some(ItemStack::new(BlockId::Planks, 5)));
    assert_eq!(slots[1], Some(ItemStack::new(BlockId::Planks, 5)));
    assert_eq!(held, None);

    // 3rd slot already has 60 planks -> per_slot = 10 / 3 = 3, slot[2] receives 3 (63), slot[0]=3, slot[1]=3, held=1.
    assert!(drag.step_left_split(2, &mut held, &mut slots[..], get_slot));
    assert_eq!(slots[0], Some(ItemStack::new(BlockId::Planks, 3)));
    assert_eq!(slots[1], Some(ItemStack::new(BlockId::Planks, 3)));
    assert_eq!(slots[2], Some(ItemStack::new(BlockId::Planks, 63)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Planks, 1)));
    assert_eq!(drag.finish_left_split(), None);

    // Single-slot begin + immediate finish returns Some(0) for normal click.
    held = Some(ItemStack::new(BlockId::Stone, 8));
    assert!(drag.begin_left_split(held.unwrap(), 0usize, None));
    assert_eq!(drag.finish_left_split(), Some(0));

    // Cap at held.count visited slots (cannot distribute 2 items across 3 slots).
    let mut two_slots = [None, None, None];
    let mut two_held = Some(ItemStack::new(BlockId::Cobblestone, 2));
    assert!(drag.begin_left_split(two_held.unwrap(), 0usize, two_slots[0]));
    assert!(drag.step_left_split(1, &mut two_held, &mut two_slots[..], get_slot));
    assert!(!drag.step_left_split(2, &mut two_held, &mut two_slots[..], get_slot));
}

#[test]
fn test_right_single_and_middle_clone_drag_state() {
    use super::SlotDragState;

    let mut drag = SlotDragState::new();
    let mut held = Some(ItemStack::new(BlockId::Glass, 3));
    let mut s0 = None;
    let mut s1 = Some(ItemStack::new(BlockId::Glass, 10));

    assert!(drag.step_right_single(0u8, &mut s0, &mut held));
    assert!(!drag.step_right_single(0u8, &mut s0, &mut held)); // already visited
    assert!(drag.step_right_single(1u8, &mut s1, &mut held));
    assert_eq!(s0, Some(ItemStack::new(BlockId::Glass, 1)));
    assert_eq!(s1, Some(ItemStack::new(BlockId::Glass, 11)));
    assert_eq!(held, Some(ItemStack::new(BlockId::Glass, 1)));
    drag.clear();

    let template = ItemStack::new(BlockId::Brick, 1);
    let mut m0 = None;
    let mut m1 = Some(ItemStack::new(BlockId::Dirt, 2));
    assert!(drag.step_middle_clone(0u8, &mut m0, template));
    assert!(!drag.step_middle_clone(1u8, &mut m1, template));
    assert_eq!(m0, Some(ItemStack::new(BlockId::Brick, 64)));
    assert_eq!(m1, Some(ItemStack::new(BlockId::Dirt, 2)));
}

#[test]
fn test_gather_matching_prefers_partial_stacks_and_respects_meta() {
    use super::gather_matching_into_held;

    let mut held = Some(ItemStack::new(BlockId::Cobblestone, 40));
    let mut full = Some(ItemStack::new(BlockId::Cobblestone, 64));
    let mut partial = Some(ItemStack::new(BlockId::Cobblestone, 20));
    let mut diff_meta = Some(ItemStack::with_meta(BlockId::Cobblestone, 10, 0, 99));
    let mut tool = Some(ItemStack::new(BlockId::IronPickaxe, 1));

    let moved = gather_matching_into_held(
        &mut held,
        &mut [&mut full, &mut partial, &mut diff_meta, &mut tool],
    );
    assert!(moved);
    assert_eq!(held, Some(ItemStack::new(BlockId::Cobblestone, 64)));
    // Partial (20) pulled first -> None; remaining 4 taken from full (64 -> 60).
    assert_eq!(partial, None);
    assert_eq!(full, Some(ItemStack::new(BlockId::Cobblestone, 60)));
    assert_eq!(diff_meta, Some(ItemStack::with_meta(BlockId::Cobblestone, 10, 0, 99)));
    assert!(tool.is_some());

    // Damageable items cannot be gathered.
    let mut held_tool = Some(ItemStack::new(BlockId::IronPickaxe, 1));
    assert!(!gather_matching_into_held(&mut held_tool, &mut [&mut tool]));
}

#[test]
fn test_return_crafting_items_returns_all_overflow_when_full() {
    let mut inv = Inventory::new();
    for s in &mut inv.hotbar {
        *s = Some(ItemStack::new(BlockId::Stone, 64));
    }
    for s in &mut inv.main {
        *s = Some(ItemStack::new(BlockId::Stone, 64));
    }
    inv.crafting_2x2[0] = Some(ItemStack::new(BlockId::Wood, 3));
    inv.crafting_3x3[1] = Some(ItemStack::new(BlockId::Diamond, 2));
    inv.held_item = Some(ItemStack::new(BlockId::Stick, 5));

    let overflow = inv.return_crafting_items();
    assert!(inv.held_item.is_none());
    assert_eq!(overflow.len(), 3);
    assert_eq!(overflow[0], ItemStack::new(BlockId::Wood, 3));
    assert_eq!(overflow[1], ItemStack::new(BlockId::Diamond, 2));
    assert_eq!(overflow[2], ItemStack::new(BlockId::Stick, 5));
}

#[test]
fn test_try_equip_if_empty_only_equips_into_empty_slot() {
    let mut inv = Inventory::new();
    inv.hotbar[0] = Some(ItemStack::new(BlockId::IronHelmet, 1));
    inv.hotbar[1] = Some(ItemStack::new(BlockId::DiamondHelmet, 1));
    inv.main[0] = Some(ItemStack::new(BlockId::Shield, 1));

    assert!(inv.try_equip_hotbar_if_empty(0));
    assert_eq!(inv.armor[0], Some(ItemStack::new(BlockId::IronHelmet, 1)));
    assert_eq!(inv.hotbar[0], None);

    // Armor slot occupied -> must NOT swap/replace.
    assert!(!inv.try_equip_hotbar_if_empty(1));
    assert_eq!(inv.armor[0], Some(ItemStack::new(BlockId::IronHelmet, 1)));
    assert_eq!(inv.hotbar[1], Some(ItemStack::new(BlockId::DiamondHelmet, 1)));

    // Offhand empty -> equips shield; occupied -> returns false.
    assert!(inv.try_equip_main_if_empty(0));
    assert_eq!(inv.offhand, Some(ItemStack::new(BlockId::Shield, 1)));
    inv.hotbar[2] = Some(ItemStack::new(BlockId::Shield, 1));
    assert!(!inv.try_equip_hotbar_if_empty(2));
}

#[test]
fn test_can_fit_stack_respects_partial_and_damageable_capacity() {
    let mut inv = Inventory::new();
    for s in &mut inv.hotbar {
        *s = Some(ItemStack::new(BlockId::Stone, 64));
    }
    for s in &mut inv.main {
        *s = Some(ItemStack::new(BlockId::Stone, 64));
    }
    // Leave 1 empty slot and 1 partial Planks slot (62 -> space 2).
    inv.main[0] = None;
    inv.main[1] = Some(ItemStack::new(BlockId::Planks, 62));

    assert!(inv.can_fit_stack(ItemStack::new(BlockId::Planks, 64)));
    assert!(inv.can_fit_stack(ItemStack::new(BlockId::Planks, 66))); // 2 + 64
    assert!(!inv.can_fit_stack(ItemStack::new(BlockId::Planks, 67)));
    assert!(inv.can_fit_stack(ItemStack::new(BlockId::IronPickaxe, 1)));
    assert!(!inv.can_fit_stack(ItemStack::new(BlockId::IronPickaxe, 2)));
}
