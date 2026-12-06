//! Rejestr metadanych niestandardowych przedmiotów (`ItemMetaStore`) współdzielony przez natywne API i Lua.

use std::collections::HashMap;

use crate::features::net::protocol::ItemMetaEntry;

use super::types::OwnerId;

/// Przechowuje definicje niestandardowych nazw, opisów (lore), tagów i efektów przedmiotów.
pub struct ItemMetaStore {
    next_id: u32,
    entries: HashMap<u32, ItemMetaEntry>,
    owners: HashMap<u32, OwnerId>,
    dirty_ids: Vec<u32>,
}

impl Default for ItemMetaStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemMetaStore {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            entries: HashMap::new(),
            owners: HashMap::new(),
            dirty_ids: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Rejestruje metadane przedmiotu lub zwraca istniejące `meta_id`, jeśli definicja jest identyczna.
    pub fn register(&mut self, owner: OwnerId, mut entry: ItemMetaEntry) -> u32 {
        if let Some((&existing_id, _)) = self.entries.iter().find(|(_, existing)| {
            existing.name == entry.name
                && existing.lore == entry.lore
                && existing.tag == entry.tag
                && existing.glint == entry.glint
                && existing.unbreakable == entry.unbreakable
                && existing.color == entry.color
        }) {
            return existing_id;
        }
        while self.next_id == 0 || self.entries.contains_key(&self.next_id) {
            self.next_id = self.next_id.wrapping_add(1).max(1);
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        entry.meta_id = id;
        self.entries.insert(id, entry);
        self.owners.insert(id, owner);
        self.dirty_ids.push(id);
        id
    }

    pub fn get(&self, meta_id: u32) -> Option<&ItemMetaEntry> {
        if meta_id == 0 {
            return None;
        }
        self.entries.get(&meta_id)
    }

    pub fn all_entries(&self) -> Vec<ItemMetaEntry> {
        let mut out: Vec<ItemMetaEntry> = self.entries.values().cloned().collect();
        out.sort_by_key(|e| e.meta_id);
        out
    }

    pub fn take_dirty_entries(&mut self) -> Vec<ItemMetaEntry> {
        if self.dirty_ids.is_empty() {
            return Vec::new();
        }
        let ids = std::mem::take(&mut self.dirty_ids);
        ids.into_iter()
            .filter_map(|id| self.entries.get(&id).cloned())
            .collect()
    }

    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let before = self.entries.len();
        self.owners.retain(|id, o| {
            if *o == owner {
                self.entries.remove(id);
                false
            } else {
                true
            }
        });
        before - self.entries.len()
    }
}
