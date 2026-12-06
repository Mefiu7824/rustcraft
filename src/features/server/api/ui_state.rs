//! Śledzenie otwartych modali serwerowych (`Grid` / `Dialog`), sidebarów i bossbarów graczy.

use std::collections::{HashMap, HashSet};

use crate::features::net::protocol::PlayerItemStack;

use super::types::OwnerId;

#[derive(Clone, Debug)]
pub enum OpenModalKind {
    Grid {
        rows: u8,
        slots: HashMap<u16, PlayerItemStack>,
    },
    Dialog {
        choice_ids: Vec<String>,
    },
}

#[derive(Clone, Debug)]
pub struct ActivePlayerModal {
    pub owner: OwnerId,
    pub modal_id: String,
    pub kind: OpenModalKind,
}

#[derive(Clone, Debug)]
struct ActiveBossBar {
    owner: OwnerId,
    players: HashSet<u32>,
}

#[derive(Default)]
pub struct UiStateManager {
    modals: HashMap<u32, ActivePlayerModal>,
    sidebar_owners: HashMap<u32, OwnerId>,
    bossbars: HashMap<String, ActiveBossBar>,
}

impl UiStateManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_modal(&mut self, player_id: u32, modal: ActivePlayerModal) -> Option<ActivePlayerModal> {
        self.modals.insert(player_id, modal)
    }

    pub fn get_modal(&self, player_id: u32) -> Option<&ActivePlayerModal> {
        self.modals.get(&player_id)
    }

    pub fn take_modal_matching(&mut self, player_id: u32, modal_id: &str) -> Option<ActivePlayerModal> {
        let matches = self
            .modals
            .get(&player_id)
            .is_some_and(|m| modal_id.is_empty() || m.modal_id == modal_id);
        if matches {
            self.modals.remove(&player_id)
        } else {
            None
        }
    }

    pub fn set_sidebar_owner(&mut self, player_id: u32, owner: OwnerId) {
        self.sidebar_owners.insert(player_id, owner);
    }

    pub fn clear_sidebar(&mut self, player_id: u32) {
        self.sidebar_owners.remove(&player_id);
    }

    pub fn upsert_bossbar(
        &mut self,
        owner: OwnerId,
        bar_id: impl Into<String>,
        players: impl IntoIterator<Item = u32>,
    ) {
        let bar_id = bar_id.into();
        let entry = self
            .bossbars
            .entry(bar_id)
            .or_insert_with(|| ActiveBossBar {
                owner,
                players: HashSet::new(),
            });
        entry.owner = owner;
        entry.players.extend(players);
    }

    pub fn remove_bossbar(&mut self, bar_id: &str) -> Option<Vec<u32>> {
        self.bossbars
            .remove(bar_id)
            .map(|b| b.players.into_iter().collect())
    }

    pub fn clear_player(&mut self, player_id: u32) {
        self.modals.remove(&player_id);
        self.sidebar_owners.remove(&player_id);
        for bar in self.bossbars.values_mut() {
            bar.players.remove(&player_id);
        }
    }

    /// Zwraca `(modals_to_close, sidebars_to_clear, bossbars_to_remove)` należące do `owner`.
    pub fn remove_by_owner(&mut self, owner: OwnerId) -> (Vec<(u32, String)>, Vec<u32>, Vec<(u32, String)>) {
        let mut modals = Vec::new();
        self.modals.retain(|&pid, modal| {
            if modal.owner == owner {
                modals.push((pid, modal.modal_id.clone()));
                false
            } else {
                true
            }
        });
        let mut sidebars = Vec::new();
        self.sidebar_owners.retain(|&pid, o| {
            if *o == owner {
                sidebars.push(pid);
                false
            } else {
                true
            }
        });
        let mut bossbars = Vec::new();
        self.bossbars.retain(|bar_id, bar| {
            if bar.owner == owner {
                for &pid in &bar.players {
                    bossbars.push((pid, bar_id.clone()));
                }
                false
            } else {
                true
            }
        });
        (modals, sidebars, bossbars)
    }
}
