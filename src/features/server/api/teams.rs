//! Zarządca drużyn serwerowych (`TeamManager`): prefiksy, kolory, friendly fire i synchronizacja z klientami.

use std::collections::HashMap;

use crate::features::net::protocol::{ServerPacket, TeamEntry, TeamMemberEntry};

use super::types::OwnerId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamDef {
    pub id: String,
    pub owner: OwnerId,
    pub prefix: String,
    pub color: [u8; 3],
    pub friendly_fire: bool,
}

#[derive(Default)]
pub struct TeamManager {
    teams: HashMap<String, TeamDef>,
    player_team: HashMap<u32, String>,
    dirty: bool,
}

impl TeamManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create(
        &mut self,
        owner: OwnerId,
        id: impl Into<String>,
        prefix: impl Into<String>,
        color: [u8; 3],
        friendly_fire: bool,
    ) {
        let id = id.into();
        if id.is_empty() {
            return;
        }
        self.teams.insert(
            id.clone(),
            TeamDef {
                id,
                owner,
                prefix: prefix.into(),
                color,
                friendly_fire,
            },
        );
        self.dirty = true;
    }

    pub fn delete(&mut self, team_id: &str) -> bool {
        if self.teams.remove(team_id).is_some() {
            self.player_team.retain(|_, tid| tid != team_id);
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn assign_player(&mut self, player_id: u32, team_id: Option<&str>) -> bool {
        match team_id {
            Some(tid) if !tid.is_empty() => {
                if !self.teams.contains_key(tid) {
                    return false;
                }
                let changed = self.player_team.get(&player_id).map(String::as_str) != Some(tid);
                if changed {
                    self.player_team.insert(player_id, tid.to_string());
                    self.dirty = true;
                }
                true
            }
            _ => self.clear_player(player_id),
        }
    }

    pub fn clear_player(&mut self, player_id: u32) -> bool {
        let removed = self.player_team.remove(&player_id).is_some();
        if removed {
            self.dirty = true;
        }
        removed
    }

    pub fn player_team(&self, player_id: u32) -> Option<&str> {
        self.player_team.get(&player_id).map(String::as_str)
    }

    pub fn get(&self, team_id: &str) -> Option<&TeamDef> {
        self.teams.get(team_id)
    }

    pub fn members(&self, team_id: &str) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .player_team
            .iter()
            .filter_map(|(&pid, tid)| (tid == team_id).then_some(pid))
            .collect();
        out.sort_unstable();
        out
    }

    /// Zwraca `true`, jeśli obaj gracze są w tej samej drużynie i drużyna ma wyłączony friendly fire.
    pub fn are_allies_no_ff(&self, player_a: u32, player_b: u32) -> bool {
        if player_a == player_b {
            return false;
        }
        let Some(team_a) = self.player_team.get(&player_a) else {
            return false;
        };
        if self.player_team.get(&player_b) != Some(team_a) {
            return false;
        }
        self.teams.get(team_a).is_some_and(|t| !t.friendly_fire)
    }

    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let before = self.teams.len();
        self.teams.retain(|_, team| team.owner != owner);
        self.player_team.retain(|_, tid| self.teams.contains_key(tid));
        let removed = before - self.teams.len();
        if removed > 0 {
            self.dirty = true;
        }
        removed
    }

    pub fn has_any_state(&self) -> bool {
        !self.teams.is_empty() || !self.player_team.is_empty()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    pub fn to_sync_packet(&self) -> ServerPacket {
        let mut teams: Vec<TeamEntry> = self
            .teams
            .values()
            .map(|t| TeamEntry {
                id: t.id.clone(),
                prefix: t.prefix.clone(),
                color: t.color,
                friendly_fire: t.friendly_fire,
            })
            .collect();
        teams.sort_by(|a, b| a.id.cmp(&b.id));

        let mut assignments: Vec<TeamMemberEntry> = self
            .player_team
            .iter()
            .map(|(&player_id, team_id)| TeamMemberEntry {
                player_id,
                team_id: team_id.clone(),
            })
            .collect();
        assignments.sort_by_key(|a| a.player_id);

        ServerPacket::TeamSync { teams, assignments }
    }
}
