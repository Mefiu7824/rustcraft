//! Autorytatywne akcje gracza na przedmiotach: interakcja z mobami, handel, łowienie ryb i jedzenie.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::entities::MobKind;
use crate::features::net::protocol::WORLD_EVENT_MOB_HIT;
use crate::features::player::ItemStack;
use crate::features::world::DimensionId;

use super::core::ServerCore;
use super::inventory_auth::{
    add_server_item, consume_prefer_selected, damage_held_tool, emit_inventory_sync,
};

impl ServerCore {
    pub fn handle_interact_mob(&mut self, id: u32, mob_id: u32) -> Result<(), &'static str> {
        let (dim, ppos, gm, held) = {
            let p = self.players.get(&id).ok_or("Unknown player")?;
            if p.is_dead || p.gamemode == 3 {
                return Err("Invalid player state");
            }
            (
                DimensionId::from_u8(p.dimension),
                Vec3::new(p.x, p.y, p.z),
                p.gamemode,
                p.held_block(),
            )
        };
        let mob_kind = {
            let mgr = self.entities.mob_manager(dim);
            let Some(mob) = mgr.mobs.iter().find(|m| m.id == mob_id && !m.is_dead) else {
                return Err("Mob not found");
            };
            if (mob.center_pos() - ppos).length_sq() > 6.0 * 6.0 {
                return Err("Mob out of reach");
            }
            mob.kind
        };
        let mut interact_event = super::api::ServerEvent::EntityInteract(
            super::api::EntityInteractEvent {
                player_id: id,
                entity_id: mob_id,
                dimension: dim,
                kind: mob_kind,
                held_item: held,
                cancelled: false,
            },
        );
        if !self.dispatch_event(&mut interact_event) {
            return Ok(());
        }
        let Some(item) = held else {
            return Ok(());
        };
        enum MobOutcome {
            None,
            Shear(Vec3, BlockId, u8),
            ConsumeItem(Vec3),
        }
        let outcome = {
            let mgr = self.entities.mob_manager_mut(dim);
            let Some(mob) = mgr.mobs.iter_mut().find(|m| m.id == mob_id && !m.is_dead) else {
                return Err("Mob not found");
            };
            if item == BlockId::Shears
                && mob.kind == MobKind::Sheep
                && !mob.is_sheared
                && !mob.is_baby
            {
                mob.is_sheared = true;
                let wool = BlockId::wool_block_from_color(mob.wool_color);
                let count = 1 + (mob.id % 3) as u8;
                MobOutcome::Shear(mob.center_pos(), wool, count)
            } else if item.is_wool() && mob.kind == MobKind::Sheep && !mob.is_baby {
                let dye = item.wool_color_index().unwrap_or(0);
                if mob.wool_color != dye || mob.is_sheared {
                    mob.wool_color = dye;
                    mob.is_sheared = false;
                    MobOutcome::ConsumeItem(mob.center_pos())
                } else {
                    MobOutcome::None
                }
            } else if mob.kind.is_tempting_item(item) {
                if mob.is_baby {
                    mob.age += 30.0;
                    MobOutcome::ConsumeItem(mob.center_pos())
                } else if mob.breed_cooldown <= 0.0 && mob.in_love <= 0.0 {
                    mob.in_love = 30.0;
                    MobOutcome::ConsumeItem(mob.center_pos())
                } else {
                    MobOutcome::None
                }
            } else {
                MobOutcome::None
            }
        };
        match outcome {
            MobOutcome::None => {}
            MobOutcome::Shear(pos, wool, count) => {
                self.entities.mobs_dirty = true;
                self.entities
                    .spawn_item(dim, pos, Vec3::new(0.0, 3.2, 0.0), wool, count);
                if matches!(gm, 0 | 2) {
                    let _ = damage_held_tool(self, id, 1);
                }
            }
            MobOutcome::ConsumeItem(pos) => {
                self.entities.mobs_dirty = true;
                super::entities::emit_world_event(self, WORLD_EVENT_MOB_HIT, dim, pos, mob_id);
                if matches!(gm, 0 | 2) && consume_prefer_selected(self, id, item) {
                    emit_inventory_sync(self, id);
                }
            }
        }
        Ok(())
    }

    pub fn handle_villager_trade(
        &mut self,
        id: u32,
        mob_id: u32,
        trade_idx: u8,
    ) -> Result<(), &'static str> {
        if !self.config.enable_villager_trading {
            self.send_system(Some(id), crate::core::i18n::t("server.villager_trading_disabled"));
            return Err("Villager trading is disabled on this server");
        }
        let (dim, ppos) = {
            let p = self.players.get(&id).ok_or("Unknown player")?;
            if p.is_dead || p.gamemode == 3 {
                return Err("Invalid player state");
            }
            (DimensionId::from_u8(p.dimension), Vec3::new(p.x, p.y, p.z))
        };
        let (cost_a, cost_b, result) = {
            let mgr = self.entities.mob_manager_mut(dim);
            let mob = mgr
                .mobs
                .iter()
                .find(|m| m.id == mob_id && !m.is_dead && m.kind == MobKind::Villager)
                .ok_or("Villager not found")?;
            if (mob.center_pos() - ppos).length_sq() > 6.5 * 6.5 {
                return Err("Villager out of reach");
            }
            let trade = mob
                .trades
                .get(trade_idx as usize)
                .ok_or("Unknown trade index")?;
            if trade.is_maxed_out() {
                return Err("Trade exhausted");
            }
            (trade.cost_a, trade.cost_b, trade.result)
        };
        let overflow = {
            let p = self.players.get_mut(&id).ok_or("Unknown player")?;
            let has_a = p.inventory.count_item(cost_a.block) >= cost_a.count as u16;
            let has_b = cost_b.is_none_or(|b| p.inventory.count_item(b.block) >= b.count as u16);
            if !has_a || !has_b {
                emit_inventory_sync(self, id);
                return Err("Insufficient trade currency");
            }
            for _ in 0..cost_a.count {
                p.inventory.consume_item(cost_a.block);
            }
            if let Some(b) = cost_b {
                for _ in 0..b.count {
                    p.inventory.consume_item(b.block);
                }
            }
            add_server_item(&mut p.inventory, result.block, result.count, result.durability)
        };
        if let Some(mob) = self
            .entities
            .mob_manager_mut(dim)
            .mobs
            .iter_mut()
            .find(|m| m.id == mob_id)
        {
            if let Some(tr) = mob.trades.get_mut(trade_idx as usize) {
                tr.uses = tr.uses.saturating_add(1);
            }
        }
        if overflow > 0 {
            self.entities
                .spawn_item(dim, ppos, Vec3::new(0.0, 2.0, 0.0), result.block, overflow);
        }
        emit_inventory_sync(self, id);
        let _ = ItemStack::new(result.block, 1);
        Ok(())
    }

    pub fn handle_fishing_action(
        &mut self,
        id: u32,
        action: u8,
        dimension: u8,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<(), &'static str> {
        if ![x, y, z].iter().all(|v| v.is_finite()) {
            return Err("Invalid fishing coordinates");
        }
        let now = self.sim_time;
        let (pdim, ppos, gm, cast_ts) = {
            let p = self.players.get(&id).ok_or("Unknown player")?;
            if p.is_dead || p.dimension != dimension || p.gamemode == 3 {
                return Err("Invalid fisher state");
            }
            if p.held_block() != Some(BlockId::FishingRod) {
                return Err("Must hold FishingRod");
            }
            (
                DimensionId::from_u8(dimension),
                Vec3::new(p.x, p.y, p.z),
                p.gamemode,
                p.fishing_cast_time,
            )
        };
        if action == 0 {
            if let Some(p) = self.players.get_mut(&id) {
                p.fishing_cast_time = Some(now);
            }
            return Ok(());
        }
        if action != 1 {
            return Err("Unknown fishing action");
        }
        if let Some(p) = self.players.get_mut(&id) {
            p.fishing_cast_time = None;
        }
        let elapsed = cast_ts.map_or(0.0, |ts| now - ts);
        if elapsed < 3.0 {
            return Err("Fishing reeled too early");
        }
        let bobber = Vec3::new(x, y, z);
        if (bobber - ppos).length_sq() > 26.0 * 26.0 {
            return Err("Bobber out of range");
        }
        let bp = bobber.floor_to_ivec();
        let in_water = [0, -1, 1].into_iter().any(|dy| {
            matches!(
                self.world.get_block(pdim, bp + IVec3::new(0, dy, 0)),
                BlockId::Water | BlockId::Kelp | BlockId::Seagrass
            )
        });
        if !in_water {
            return Err("Bobber not in water");
        }
        if matches!(gm, 0 | 2) {
            let _ = damage_held_tool(self, id, 1);
        }
        let roll = ((now * 1000.0) as u32 ^ id.wrapping_mul(2654435761)) % 20;
        let caught = if roll < 10 {
            BlockId::RawCod
        } else if roll < 15 {
            BlockId::RawSalmon
        } else if roll < 17 {
            BlockId::Pufferfish
        } else if roll.is_multiple_of(2) {
            BlockId::GoldOunce
        } else {
            BlockId::Bone
        };
        let pull = (ppos - bobber).normalized() * 9.0 + Vec3::new(0.0, 4.5, 0.0);
        self.entities
            .spawn_item(pdim, bobber + Vec3::new(0.0, 0.2, 0.0), pull, caught, 1);
        Ok(())
    }

    pub fn handle_consume_held_item(&mut self, id: u32) -> Result<(), &'static str> {
        let Some(p) = self.players.get(&id) else {
            return Err("Unknown player");
        };
        if p.is_dead || matches!(p.gamemode, 1 | 3) {
            return Ok(());
        }
        let Some(food) = p.held_block().filter(|b| b.is_food()) else {
            emit_inventory_sync(self, id);
            return Err("Held item is not food");
        };
        let Some((nutrition, saturation)) = food.food_nutrition() else {
            emit_inventory_sync(self, id);
            return Err("Food has no nutrition data");
        };
        if p.hunger >= p.max_hunger {
            return Err("Hunger is already full");
        }
        if !consume_prefer_selected(self, id, food) {
            return Err("Food is no longer available");
        }
        if let Some(player) = self.players.get_mut(&id) {
            player.hunger = (player.hunger + nutrition).min(player.max_hunger);
            player.saturation = (player.saturation + saturation).min(player.hunger);
        }
        self.set_player_eating(id, 0);
        emit_inventory_sync(self, id);
        self.send_vitals(id);
        Ok(())
    }
}
