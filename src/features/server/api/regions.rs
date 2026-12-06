//! Przestrzenny menedżer regionów (`RegionManager`) z indeksowaniem po chunkach i śledzeniem wejść/wyjść graczy.
//! Pozwala definiować strefy AABB/Sphere z flagami `RegionFlags` (pvp, build, break, interact, fall_damage, hunger).

use std::collections::{HashMap, HashSet};

use crate::core::math::{IVec3, Vec3};
use crate::features::world::DimensionId;

use super::types::{OwnerId, RegionFlags, RegionShape};

/// Nazwany obszar przestrzenny w konkretnym wymiarze z zestawem flag rozgrywki.
#[derive(Clone, Debug)]
pub struct Region {
    pub id: String,
    pub owner: OwnerId,
    pub dimension: DimensionId,
    pub shape: RegionShape,
    pub flags: RegionFlags,
}

/// Indeksowany chunkowo rejestr regionów serwera oraz przynależności graczy do stref.
#[derive(Default)]
pub struct RegionManager {
    regions: HashMap<String, Region>,
    chunk_index: HashMap<(DimensionId, i32, i32), Vec<String>>,
    player_regions: HashMap<u32, HashSet<String>>,
}

impl RegionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dodaje lub nadpisuje region i aktualizuje indeks chunkowy.
    pub fn define(&mut self, region: Region) {
        if self.regions.contains_key(&region.id) {
            self.remove(&region.id);
        }
        let (min_cx, max_cx, min_cz, max_cz) = region.shape.chunk_bounds();
        // DLACZEGO: Ograniczamy rozpiętość indeksowanych chunków dla ekstremalnie dużych sfer/pudeł,
        // aby przypadkowe podanie ±100_000 w skrypcie nie zawiesiło serwera alokacją milionów wpisów.
        let clamped_min_cx = min_cx.max(-512);
        let clamped_max_cx = max_cx.min(512);
        let clamped_min_cz = min_cz.max(-512);
        let clamped_max_cz = max_cz.min(512);
        for cx in clamped_min_cx..=clamped_max_cx {
            for cz in clamped_min_cz..=clamped_max_cz {
                self.chunk_index
                    .entry((region.dimension, cx, cz))
                    .or_default()
                    .push(region.id.clone());
            }
        }
        self.regions.insert(region.id.clone(), region);
    }

    /// Wygodny skrót do rejestracji prostopadłościennego regionu AABB.
    pub fn define_box(
        &mut self,
        owner: OwnerId,
        id: impl Into<String>,
        dimension: DimensionId,
        a: IVec3,
        b: IVec3,
        flags: RegionFlags,
    ) {
        self.define(Region {
            id: id.into(),
            owner,
            dimension,
            shape: RegionShape::aabb(a, b),
            flags,
        });
    }

    /// Wygodny skrót do rejestracji sferycznego regionu.
    pub fn define_sphere(
        &mut self,
        owner: OwnerId,
        id: impl Into<String>,
        dimension: DimensionId,
        center: Vec3,
        radius: f32,
        flags: RegionFlags,
    ) {
        self.define(Region {
            id: id.into(),
            owner,
            dimension,
            shape: RegionShape::sphere(center, radius),
            flags,
        });
    }

    /// Usuwa pojedynczy region po identyfikatorze.
    pub fn remove(&mut self, id: &str) -> bool {
        let Some(region) = self.regions.remove(id) else {
            return false;
        };
        let (min_cx, max_cx, min_cz, max_cz) = region.shape.chunk_bounds();
        let clamped_min_cx = min_cx.max(-512);
        let clamped_max_cx = max_cx.min(512);
        let clamped_min_cz = min_cz.max(-512);
        let clamped_max_cz = max_cz.min(512);
        for cx in clamped_min_cx..=clamped_max_cx {
            for cz in clamped_min_cz..=clamped_max_cz {
                let key = (region.dimension, cx, cz);
                if let Some(bucket) = self.chunk_index.get_mut(&key) {
                    bucket.retain(|rid| rid != id);
                    if bucket.is_empty() {
                        self.chunk_index.remove(&key);
                    }
                }
            }
        }
        for set in self.player_regions.values_mut() {
            set.remove(id);
        }
        true
    }

    /// Usuwa wszystkie regiony należące do danego `OwnerId`. Zwraca liczbę usuniętych regionów.
    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let ids: Vec<String> = self
            .regions
            .values()
            .filter(|r| r.owner == owner)
            .map(|r| r.id.clone())
            .collect();
        let count = ids.len();
        for id in ids {
            self.remove(&id);
        }
        count
    }

    pub fn get(&self, id: &str) -> Option<&Region> {
        self.regions.get(id)
    }

    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    /// Zwraca posortowaną listę ID regionów zawierających punkt `pos` w danym wymiarze.
    pub fn regions_at_point(&self, dimension: DimensionId, pos: Vec3) -> Vec<String> {
        if self.regions.is_empty() {
            return Vec::new();
        }
        let cx = (pos.x.floor() as i32) >> 4;
        let cz = (pos.z.floor() as i32) >> 4;
        let Some(candidates) = self.chunk_index.get(&(dimension, cx, cz)) else {
            return Vec::new();
        };
        let mut matched: Vec<String> = candidates
            .iter()
            .filter(|rid| {
                self.regions
                    .get(rid.as_str())
                    .is_some_and(|r| r.shape.contains_point(pos))
            })
            .cloned()
            .collect();
        matched.sort();
        matched.dedup();
        matched
    }

    /// Zwraca posortowaną listę ID regionów zawierających blok `pos` w danym wymiarze.
    pub fn regions_at_block(&self, dimension: DimensionId, pos: IVec3) -> Vec<String> {
        if self.regions.is_empty() {
            return Vec::new();
        }
        let cx = pos.x >> 4;
        let cz = pos.z >> 4;
        let Some(candidates) = self.chunk_index.get(&(dimension, cx, cz)) else {
            return Vec::new();
        };
        let mut matched: Vec<String> = candidates
            .iter()
            .filter(|rid| {
                self.regions
                    .get(rid.as_str())
                    .is_some_and(|r| r.shape.contains_block(pos))
            })
            .cloned()
            .collect();
        matched.sort();
        matched.dedup();
        matched
    }

    /// Oblicza efektywne (najbardziej restrykcyjne) flagi dla punktu w świecie.
    pub fn effective_flags_at_point(&self, dimension: DimensionId, pos: Vec3) -> RegionFlags {
        let mut flags = RegionFlags::default();
        if self.regions.is_empty() {
            return flags;
        }
        let cx = (pos.x.floor() as i32) >> 4;
        let cz = (pos.z.floor() as i32) >> 4;
        if let Some(candidates) = self.chunk_index.get(&(dimension, cx, cz)) {
            for rid in candidates {
                if let Some(region) = self.regions.get(rid.as_str()) {
                    if region.shape.contains_point(pos) {
                        flags.merge_restrictive(&region.flags);
                    }
                }
            }
        }
        flags
    }

    /// Oblicza efektywne (najbardziej restrykcyjne) flagi dla pozycji bloku.
    pub fn effective_flags_at_block(&self, dimension: DimensionId, pos: IVec3) -> RegionFlags {
        let mut flags = RegionFlags::default();
        if self.regions.is_empty() {
            return flags;
        }
        let cx = pos.x >> 4;
        let cz = pos.z >> 4;
        if let Some(candidates) = self.chunk_index.get(&(dimension, cx, cz)) {
            for rid in candidates {
                if let Some(region) = self.regions.get(rid.as_str()) {
                    if region.shape.contains_block(pos) {
                        flags.merge_restrictive(&region.flags);
                    }
                }
            }
        }
        flags
    }

    /// Zwraca migawkę zbioru regionów, w których aktualnie przebywa gracz.
    pub fn player_regions_snapshot(&self, player_id: u32) -> HashSet<String> {
        self.player_regions
            .get(&player_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Przywraca poprzedni zbiór regionów gracza (np. gdy wejście do regionu zostało anulowane).
    pub fn restore_player_regions(&mut self, player_id: u32, prev: HashSet<String>) {
        if prev.is_empty() {
            self.player_regions.remove(&player_id);
        } else {
            self.player_regions.insert(player_id, prev);
        }
    }

    /// Aktualizuje zbiór regionów gracza dla nowej pozycji i zwraca `(entered, left)`.
    pub fn update_player_regions(
        &mut self,
        player_id: u32,
        dimension: DimensionId,
        pos: Vec3,
    ) -> (Vec<String>, Vec<String>) {
        if self.regions.is_empty() && !self.player_regions.contains_key(&player_id) {
            return (Vec::new(), Vec::new());
        }
        let current_vec = self.regions_at_point(dimension, pos);
        let current: HashSet<String> = current_vec.into_iter().collect();
        let previous = self
            .player_regions
            .get(&player_id)
            .cloned()
            .unwrap_or_default();

        let mut entered: Vec<String> = current.difference(&previous).cloned().collect();
        let mut left: Vec<String> = previous.difference(&current).cloned().collect();
        entered.sort();
        left.sort();

        if current.is_empty() {
            self.player_regions.remove(&player_id);
        } else {
            self.player_regions.insert(player_id, current);
        }
        (entered, left)
    }

    /// Czyści stan śledzenia regionów dla rozłączonego gracza.
    pub fn clear_player(&mut self, player_id: u32) {
        self.player_regions.remove(&player_id);
    }
}
