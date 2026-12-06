//! Serwerowy menedżer hologramów 3D (`HologramManager`).
//! Zarządza cyklem życia napisów unoszących się w świecie, czyszczeniem per `OwnerId`/świat i deltami `HologramSync`.

use std::collections::HashMap;

use crate::core::math::Vec3;
use crate::features::net::protocol::{HologramEntry, HologramOp, MAX_SYNCED_HOLOGRAMS};

use super::types::OwnerId;

const MAX_HOLOGRAM_LINES: usize = 16;

#[derive(Clone, Debug)]
pub struct ManagedHologram {
    pub owner: OwnerId,
    pub world_id: u16,
    pub entry: HologramEntry,
}

#[derive(Default)]
pub struct HologramManager {
    entries: HashMap<u32, ManagedHologram>,
    next_id: u32,
    dirty_ops: Vec<(u16, HologramOp)>,
}

impl HologramManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(
        &mut self,
        owner: OwnerId,
        world_id: u16,
        dimension: u8,
        pos: Vec3,
        lines: Vec<String>,
    ) -> Result<u32, &'static str> {
        if ![pos.x, pos.y, pos.z].iter().all(|v| v.is_finite()) {
            return Err("Hologram position must be finite");
        }
        if self.entries.len() >= MAX_SYNCED_HOLOGRAMS {
            return Err("Maximum hologram limit reached");
        }
        let id = self.next_id.max(1);
        self.next_id = id.wrapping_add(1).max(1);
        let entry = HologramEntry {
            id,
            dimension,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            lines: sanitize_lines(lines),
        };
        self.dirty_ops
            .push((world_id, HologramOp::Upsert(entry.clone())));
        self.entries.insert(
            id,
            ManagedHologram {
                owner,
                world_id,
                entry,
            },
        );
        Ok(id)
    }

    pub fn get(&self, id: u32) -> Option<&ManagedHologram> {
        self.entries.get(&id)
    }

    pub fn set_lines(&mut self, id: u32, lines: Vec<String>) -> bool {
        let Some(h) = self.entries.get_mut(&id) else {
            return false;
        };
        h.entry.lines = sanitize_lines(lines);
        self.dirty_ops
            .push((h.world_id, HologramOp::Upsert(h.entry.clone())));
        true
    }

    pub fn move_to(&mut self, id: u32, pos: Vec3) -> bool {
        if ![pos.x, pos.y, pos.z].iter().all(|v| v.is_finite()) {
            return false;
        }
        let Some(h) = self.entries.get_mut(&id) else {
            return false;
        };
        h.entry.x = pos.x;
        h.entry.y = pos.y;
        h.entry.z = pos.z;
        self.dirty_ops
            .push((h.world_id, HologramOp::Upsert(h.entry.clone())));
        true
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let Some(removed) = self.entries.remove(&id) else {
            return false;
        };
        self.dirty_ops
            .push((removed.world_id, HologramOp::Remove { id }));
        true
    }

    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let doomed: Vec<(u32, u16)> = self
            .entries
            .iter()
            .filter(|(_, h)| h.owner == owner)
            .map(|(&id, h)| (id, h.world_id))
            .collect();
        for &(id, wid) in &doomed {
            self.entries.remove(&id);
            self.dirty_ops.push((wid, HologramOp::Remove { id }));
        }
        doomed.len()
    }

    pub fn remove_by_world(&mut self, world_id: u16) -> usize {
        let doomed: Vec<u32> = self
            .entries
            .iter()
            .filter(|(_, h)| h.world_id == world_id)
            .map(|(&id, _)| id)
            .collect();
        for &id in &doomed {
            self.entries.remove(&id);
            self.dirty_ops.push((world_id, HologramOp::Remove { id }));
        }
        doomed.len()
    }

    pub fn snapshot_ops_for_world(&self, world_id: u16) -> Vec<HologramOp> {
        let mut list: Vec<HologramEntry> = self
            .entries
            .values()
            .filter(|h| h.world_id == world_id)
            .map(|h| h.entry.clone())
            .collect();
        list.sort_by_key(|e| e.id);
        list.into_iter().map(HologramOp::Upsert).collect()
    }

    pub fn take_dirty_ops(&mut self) -> Vec<(u16, HologramOp)> {
        std::mem::take(&mut self.dirty_ops)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn sanitize_lines(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .take(MAX_HOLOGRAM_LINES)
        .map(|s| s.chars().take(128).collect())
        .collect()
}
