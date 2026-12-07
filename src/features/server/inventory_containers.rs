//! Autorytatywny crafting po stronie serwera oraz transakcje skrzyń i pieców z zasadą zachowania masy.

use std::collections::HashMap;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{
    ChestSnapshot, FurnaceSnapshot, InventorySnapshot, ServerPacket,
};
use crate::features::player::ItemStack;
use crate::features::world::{ChestData, DimensionId, FurnaceData};

use super::core::{ServerCore, ServerOutgoing};
use super::inventory_auth::{
    add_server_item, add_server_item_meta, emit_inventory_sync, multiset_signature,
    stack_from_net, valid_armor_slots,
};
use super::sim_interact::{chest_to_snapshot, furnace_to_snapshot};

impl ServerCore {
    pub fn handle_craft_recipe(
        &mut self,
        id: u32,
        grid_size: u8,
        pattern: &[u8],
        times: u8,
        to_cursor: bool,
    ) -> Result<(), &'static str> {
        let (dim, ppos) = {
            let p = self.players.get(&id).ok_or("Unknown player")?;
            if p.is_dead {
                return Err("Dead player cannot craft");
            }
            (DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z))
        };
        if !matches!(grid_size, 2 | 3) || pattern.len() != (grid_size * grid_size) as usize {
            return Err("Invalid craft grid");
        }
        if grid_size == 3 {
            let c = ppos.floor_to_ivec();
            let has_table = (-8..=8).any(|dy| {
                (-8..=8).any(|dz| {
                    (-8..=8).any(|dx| {
                        self.world.get_block(dim, c + IVec3::new(dx, dy, dz))
                            == BlockId::CraftingTable
                    })
                })
            });
            if !has_table {
                return Err("No crafting table nearby");
            }
        }
        let mut grid = [None; 9];
        for (i, &b) in pattern.iter().enumerate() {
            let bid = BlockId::from_u8(b);
            if bid != BlockId::Air {
                grid[i] = Some(ItemStack::new(bid, 1));
            }
        }
        let res = self
            .recipe_book
            .match_grid(&grid[..pattern.len()], grid_size as usize, grid_size as usize)
            .ok_or("Unknown crafting recipe")?;

        let mut needed: HashMap<BlockId, u16> = HashMap::new();
        for st in grid[..pattern.len()].iter().flatten() {
            *needed.entry(st.block).or_insert(0) += 1;
        }
        if needed.is_empty() {
            return Err("Empty craft grid");
        }

        let times = times.clamp(1, 64);
        let mut crafted = false;
        let mut overflows = Vec::new();
        {
            let p = self.players.get_mut(&id).ok_or("Unknown player")?;
            let count_available = |p: &super::core::ServerPlayer, block: BlockId| -> u16 {
                let inv_cnt = p.inventory.count_item(block);
                let cur_cnt = p
                    .cursor_item
                    .filter(|c| c.block == block)
                    .map_or(0, |c| c.count as u16);
                inv_cnt + cur_cnt
            };
            let consume_one_available = |p: &mut super::core::ServerPlayer, block: BlockId| -> bool {
                if p.inventory.consume_item(block) {
                    return true;
                }
                if let Some(c) = &mut p.cursor_item {
                    if c.block == block && c.count > 0 {
                        if c.count > 1 {
                            c.count -= 1;
                        } else {
                            p.cursor_item = None;
                        }
                        return true;
                    }
                }
                false
            };
            for _ in 0..times {
                if !needed
                    .iter()
                    .all(|(&b, &n)| count_available(p, b) >= n)
                {
                    break;
                }
                for (&b, &n) in &needed {
                    for _ in 0..n {
                        let _ = consume_one_available(p, b);
                    }
                }
                if to_cursor {
                    if let Some(existing_cursor) = p.cursor_item {
                        let stacks_with_cursor = !res.block.is_damageable()
                            && existing_cursor.block == res.block
                            && existing_cursor.meta_id == res.meta_id
                            && existing_cursor.count as u16 + res.count as u16 <= 64;
                        if !stacks_with_cursor {
                            p.cursor_item = None;
                            let rem = add_server_item_meta(
                                &mut p.inventory,
                                existing_cursor.block,
                                existing_cursor.count,
                                existing_cursor.durability,
                                existing_cursor.meta_id,
                            );
                            if rem > 0 {
                                overflows.push((existing_cursor.block, rem));
                            }
                        }
                    }
                    if let Some(cursor) = &mut p.cursor_item {
                        cursor.count += res.count;
                    } else {
                        p.cursor_item = Some(res);
                    }
                } else {
                    let rem =
                        add_server_item(&mut p.inventory, res.block, res.count, res.durability);
                    if rem > 0 {
                        overflows.push((res.block, rem));
                    }
                }
                crafted = true;
            }
        }
        for (blk, cnt) in overflows {
            self.entities
                .spawn_item(dim, ppos, Vec3::new(0.0, 2.0, 0.0), blk, cnt);
        }
        if !crafted {
            emit_inventory_sync(self, id);
            return Err("Missing crafting ingredients");
        }
        emit_inventory_sync(self, id);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_container_action(
        &mut self,
        id: u32,
        base_rev: u32,
        _inv_rev: u32,
        dimension: u8,
        kind: u8,
        x: i32,
        y: i32,
        z: i32,
        inv: InventorySnapshot,
        chest: Option<ChestSnapshot>,
        furnace: Option<FurnaceSnapshot>,
    ) -> Result<(), &'static str> {
        let p = self.players.get(&id).ok_or("Unknown player")?;
        if p.is_dead || p.dimension != dimension || p.gamemode == 3 {
            return Err("Invalid player container state");
        }
        let pos = IVec3::new(x, y, z);
        let max_reach_sq = if p.gamemode == 1 { 7.5 * 7.5 } else { 6.5 * 6.5 };
        if (Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) - Vec3::new(p.x, p.y, p.z))
            .length_sq()
            > max_reach_sq
        {
            return Err("Container out of reach");
        }
        let dim = DimensionId::from_u8(dimension);
        let current_rev = self.sim.container_rev(dim, pos);
        if base_rev != 0 && current_rev != 0 && base_rev != current_rev {
            crate::server_warn!(
                "[DESYNC] Player '{}' (ID {}) stale container rev at ({}, {}, {}, dim={}): client base_rev={} vs server rev={}; resyncing",
                p.nickname,
                id,
                x,
                y,
                z,
                dimension,
                base_rev,
                current_rev
            );
            emit_inventory_sync(self, id);
            if kind == 1 {
                let cur = self.sim.chests.get(&(dim, pos)).cloned().unwrap_or_else(ChestData::new);
                self.emit(ServerOutgoing::ToPlayer(
                    id,
                    ServerPacket::ContainerSync {
                        rev: current_rev,
                        dimension,
                        kind: 1,
                        x,
                        y,
                        z,
                        chest: Some(chest_to_snapshot(pos, &cur)),
                        furnace: None,
                    },
                ));
            } else if kind == 2 {
                let cur = self.sim.furnaces.get(&(dim, pos)).cloned().unwrap_or_else(FurnaceData::new);
                self.emit(ServerOutgoing::ToPlayer(
                    id,
                    ServerPacket::ContainerSync {
                        rev: current_rev,
                        dimension,
                        kind: 2,
                        x,
                        y,
                        z,
                        chest: None,
                        furnace: Some(furnace_to_snapshot(pos, &cur)),
                    },
                ));
            }
            return Err("Stale container revision");
        }
        let new_hotbar = inv.hotbar.map(stack_from_net);
        let new_main = inv.main.map(stack_from_net);
        let new_armor = inv.armor.map(stack_from_net);
        let new_offhand = stack_from_net(inv.offhand);
        let new_cursor = stack_from_net(inv.cursor);

        let before_player: Vec<Option<ItemStack>> = p
            .inventory
            .hotbar
            .into_iter()
            .chain(p.inventory.main)
            .chain(p.inventory.armor)
            .chain(std::iter::once(p.inventory.offhand))
            .chain(std::iter::once(p.cursor_item))
            .collect();
        let after_player: Vec<Option<ItemStack>> = new_hotbar
            .into_iter()
            .chain(new_main)
            .chain(new_armor)
            .chain(std::iter::once(new_offhand))
            .chain(std::iter::once(new_cursor))
            .collect();
        let is_survival = p.gamemode == 0;

        match kind {
            1 if self.world.get_block(dim, pos) == BlockId::Chest => {
                let snap = chest.ok_or("Missing chest payload")?;
                let new_chest = ChestData {
                    items: snap.items.map(stack_from_net),
                };
                if is_survival {
                    let cur_chest = self.sim.chests.get(&(dim, pos)).map_or([None; 27], |c| c.items);
                    let before = multiset_signature(before_player.iter().chain(cur_chest.iter()));
                    let after =
                        multiset_signature(after_player.iter().chain(new_chest.items.iter()));
                    if !valid_armor_slots(&new_armor) || before != after {
                        let nick = self
                            .players
                            .get(&id)
                            .map_or("<unknown>", |pl| pl.nickname.as_str());
                        crate::server_warn!(
                            "[DESYNC] Player '{}' (ID {}) chest conservation/armor check failed at ({}, {}, {}, dim={}); resyncing chest & inventory",
                            nick,
                            id,
                            x,
                            y,
                            z,
                            dimension
                        );
                        emit_inventory_sync(self, id);
                        let resync = chest_to_snapshot(pos, &ChestData { items: cur_chest });
                        self.emit(ServerOutgoing::ToPlayer(
                            id,
                            ServerPacket::ContainerSync {
                                rev: current_rev,
                                dimension,
                                kind: 1,
                                x,
                                y,
                                z,
                                chest: Some(resync),
                                furnace: None,
                            },
                        ));
                        return Err("Chest item conservation failed");
                    }
                }
                if let Some(p) = self.players.get_mut(&id) {
                    p.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
                    p.inventory.hotbar = new_hotbar;
                    p.inventory.main = new_main;
                    p.inventory.armor = new_armor;
                    p.inventory.offhand = new_offhand;
                    p.cursor_item = new_cursor;
                }
                self.sim.chests.insert((dim, pos), new_chest);
                self.sim.bump_container_rev(dim, pos);
                self.mark_container_dirty(dim, pos);
            }
            2 if matches!(
                self.world.get_block(dim, pos),
                BlockId::Furnace | BlockId::FurnaceLit
            ) =>
            {
                let snap = furnace.ok_or("Missing furnace payload")?;
                let existing = self
                    .sim
                    .furnaces
                    .get(&(dim, pos))
                    .cloned()
                    .unwrap_or_else(FurnaceData::new);
                let new_in = stack_from_net(snap.input);
                let new_fuel = stack_from_net(snap.fuel);
                let new_out = stack_from_net(snap.output);
                if is_survival {
                    let cur_items = [existing.input, existing.fuel, existing.output];
                    let nxt_items = [new_in, new_fuel, new_out];
                    let before = multiset_signature(before_player.iter().chain(cur_items.iter()));
                    let after = multiset_signature(after_player.iter().chain(nxt_items.iter()));
                    let output_valid = match (existing.output, new_out) {
                        (_, None) => true,
                        (Some(cur), Some(nxt)) => cur.block == nxt.block && nxt.count <= cur.count,
                        (None, Some(_)) => false,
                    };
                    if !valid_armor_slots(&new_armor) || !output_valid || before != after {
                        let nick = self
                            .players
                            .get(&id)
                            .map_or("<unknown>", |pl| pl.nickname.as_str());
                        crate::server_warn!(
                            "[DESYNC] Player '{}' (ID {}) furnace conservation/output/armor check failed at ({}, {}, {}, dim={}); resyncing furnace & inventory",
                            nick,
                            id,
                            x,
                            y,
                            z,
                            dimension
                        );
                        emit_inventory_sync(self, id);
                        let resync = furnace_to_snapshot(pos, &existing);
                        self.emit(ServerOutgoing::ToPlayer(
                            id,
                            ServerPacket::ContainerSync {
                                rev: current_rev,
                                dimension,
                                kind: 2,
                                x,
                                y,
                                z,
                                chest: None,
                                furnace: Some(resync),
                            },
                        ));
                        return Err("Furnace item conservation failed");
                    }
                }
                if let Some(p) = self.players.get_mut(&id) {
                    p.selected_hotbar_slot = inv.selected_hotbar_slot.min(9);
                    p.inventory.hotbar = new_hotbar;
                    p.inventory.main = new_main;
                    p.inventory.armor = new_armor;
                    p.inventory.offhand = new_offhand;
                    p.cursor_item = new_cursor;
                }
                let updated = FurnaceData {
                    input: new_in,
                    fuel: new_fuel,
                    output: new_out,
                    burn_time_remaining: existing.burn_time_remaining,
                    burn_time_total: existing.burn_time_total,
                    cook_progress: existing.cook_progress,
                };
                self.sim.furnaces.insert((dim, pos), updated);
                self.sim.bump_container_rev(dim, pos);
                self.mark_container_dirty(dim, pos);
            }
            _ => {
                emit_inventory_sync(self, id);
                return Err("Container block mismatch");
            }
        }
        Ok(())
    }
}
