//! Synchronizacja stanu lokalnego serwera (`LocalServerSession`) z powrotem do `World` na potrzeby zapisu `RUSTCRAFT11`.

use std::sync::Arc;

use crate::core::math::IVec3;
use crate::features::player::{GameMode, Player};
use crate::features::world::{Chunk, World};

use super::local_session::LocalServerSession;

impl LocalServerSession {
    /// Synchronizuje stan chunków, portali, pogody, kontenerów i bytów z powrotem do `World` na potrzeby zapisu `RUSTCRAFT11`.
    pub fn sync_into_world_for_save(&self, world: &mut World) {
        world.time_of_day = self.core.time_of_day;
        world.weather = self.core.sim.weather.clone();
        world.portals = self.core.portals.clone();
        world.next_portal_id = self.core.next_portal_id;
        let (sx, sy, sz) = self.core.config.spawn_pos;
        world.world_spawn = Some(crate::core::math::Vec3::new(sx, sy, sz));
        world.gamemode = GameMode::from_u8(self.core.authoritative_gamemode(self.local_player_id));

        let active_dim = world.active_dimension;
        let other_dim = world.other_dim.dimension;
        for (&key, sc) in self.core.world.dim_map(active_dim) {
            if sc.dirty_disk || sc.chunk.dirty || !world.chunks.contains_key(&key) {
                let copy = Chunk::from_arcs_with_fluid_meta(
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                    sc.chunk.dirty,
                );
                world.chunks.insert(key, copy);
            }
        }
        for (&key, sc) in self.core.world.dim_map(other_dim) {
            if sc.dirty_disk || sc.chunk.dirty || !world.other_dim.chunks.contains_key(&key) {
                let copy = Chunk::from_arcs_with_fluid_meta(
                    sc.chunk.cx,
                    sc.chunk.cz,
                    Arc::clone(&sc.chunk.blocks),
                    Arc::clone(&sc.chunk.biomes),
                    sc.chunk.fluid_meta.as_ref().map(Arc::clone),
                    sc.chunk.dirty,
                );
                world.other_dim.chunks.insert(key, copy);
            }
        }

        world.chests.clear();
        world.other_dim.chests.clear();
        for (&(dim, pos), chest) in &self.core.sim.chests {
            if dim == active_dim {
                world.chests.insert(pos, chest.clone());
            } else {
                world.other_dim.chests.insert(pos, chest.clone());
            }
        }
        world.furnaces.clear();
        world.other_dim.furnaces.clear();
        for (&(dim, pos), furnace) in &self.core.sim.furnaces {
            if dim == active_dim {
                world.furnaces.insert(pos, furnace.clone());
            } else {
                world.other_dim.furnaces.insert(pos, furnace.clone());
            }
        }
        world.saved_entities = self.core.entities.to_saved_entities();
    }

    /// Synchronizuje autorytatywne pola gracza (łóżko, ogień, efekty, przedmiot pod kursorem) przed serializacją.
    pub fn sync_player_for_save(&self, player: &mut Player) {
        if let Some(sp) = self.core.players.get(&self.local_player_id) {
            player.spawn_point = sp.spawn_point.map(|(x, y, z)| IVec3::new(x, y, z));
            player.fire_timer = sp.fire_timer.max(0.0);
            player.jump_boost_amplifier = sp.jump_boost_amplifier;
            player.jump_boost_timer = sp.jump_boost_timer.max(0.0);
            player.inventory.held_item = sp.cursor_item;
        }
    }

    /// Zapisuje zmienione magazyny skryptów (`store.*`) do `saves/slot_X/script_data/`.
    pub fn save_script_stores(&mut self) -> Result<usize, String> {
        let Some(host) = self.core.scripts.as_mut() else {
            return Ok(0);
        };
        host.save_stores()
    }
}
