//! Synchronizacja stanu lokalnego serwera (`LocalServerSession`) z powrotem do `World` na potrzeby zapisu `RUSTCRAFT10`.

use std::sync::Arc;

use crate::features::player::GameMode;
use crate::features::world::{Chunk, World};

use super::local_session::LocalServerSession;

impl LocalServerSession {
    /// Synchronizuje stan chunków, portali, pogody i kontenerów z powrotem do `World` na potrzeby zapisu `RUSTCRAFT10`.
    pub fn sync_into_world_for_save(&self, world: &mut World) {
        world.time_of_day = self.core.time_of_day;
        world.weather = self.core.sim.weather.clone();
        world.portals = self.core.portals.clone();
        world.next_portal_id = self.core.next_portal_id;
        world.gamemode = if self.core.authoritative_gamemode(self.local_player_id) == 1 {
            GameMode::Creative
        } else {
            GameMode::Survival
        };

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
    }
}
