//! Rozwiązywanie reguł playlisty wg wymiaru i biomu, izolacja utworów wymiarowych oraz ważone losowanie.
//! Czysta logika domenowa bez `#[cfg]` — wyklucza utwory przypisane wyłącznie do innego wymiaru z wildcardu `"*"`.

use std::path::Path;

use crate::features::world::{Biome, DimensionId};

use super::playlist::{PlaylistConfig, PlaylistRule, PlaylistTrigger};
use super::types::SoundtrackTrack;

pub(super) fn normalize_track_ref(raw: &str) -> String {
    raw.trim().replace('\\', "/").to_ascii_lowercase()
}

pub(super) fn track_matches_ref(track: &SoundtrackTrack, base_dir: &Path, normalized_ref: &str) -> bool {
    if normalized_ref == "*" {
        return true;
    }
    if let Ok(rel) = track.file_path.strip_prefix(base_dir) {
        if normalize_track_ref(&rel.to_string_lossy()) == normalized_ref {
            return true;
        }
    }
    if let Some(fname) = track.file_path.file_name().and_then(|n| n.to_str()) {
        if normalize_track_ref(fname) == normalized_ref {
            return true;
        }
    }
    let full = normalize_track_ref(&track.file_path.to_string_lossy());
    full == normalized_ref || full.ends_with(&format!("/{normalized_ref}"))
}

fn is_track_playable(track: &SoundtrackTrack) -> bool {
    track.file_path.exists() || track.sample.is_some() || track.embedded_data.is_some()
}

fn rule_effective_dimension(rule: &PlaylistRule) -> Option<DimensionId> {
    if let Some(dim) = rule.dimension {
        return Some(dim);
    }
    match &rule.trigger {
        PlaylistTrigger::Dimension(dim) => Some(*dim),
        PlaylistTrigger::Biome(_) => Some(DimensionId::Overworld),
        PlaylistTrigger::Any | PlaylistTrigger::Event(_) => None,
    }
}

fn rule_explicitly_references_track(
    rule: &PlaylistRule,
    track: &SoundtrackTrack,
    base_dir: &Path,
) -> bool {
    rule.tracks.iter().any(|entry| {
        let norm = normalize_track_ref(&entry.file);
        norm != "*" && track_matches_ref(track, base_dir, &norm)
    })
}

impl PlaylistConfig {
    /// Logs a warning for every track file referenced by playlist rules that is not present in `tracks`.
    pub fn warn_missing_tracks(&self, tracks: &[SoundtrackTrack], base_dir: &Path) {
        for rule in &self.rules {
            for entry in &rule.tracks {
                let norm = normalize_track_ref(&entry.file);
                if norm == "*" {
                    continue;
                }
                let found = tracks
                    .iter()
                    .any(|t| is_track_playable(t) && track_matches_ref(t, base_dir, &norm));
                if !found {
                    crate::log_warn!(
                        "SOUNDTRACK",
                        "Playlist rule '{}' references missing track '{}' — skipping",
                        rule.id,
                        entry.file
                    );
                }
            }
        }
    }

    /// Returns `true` when `track` is explicitly referenced only by rules targeting a dimension
    /// different from `dimension` (e.g. a Rether-only track must never leak into Overworld `"*"`).
    pub fn is_track_exclusive_to_other_dimension(
        &self,
        track: &SoundtrackTrack,
        base_dir: &Path,
        dimension: DimensionId,
    ) -> bool {
        let mut claimed_for_target = false;
        let mut claimed_for_other = false;

        for rule in &self.rules {
            if !rule_explicitly_references_track(rule, track, base_dir) {
                continue;
            }
            match rule_effective_dimension(rule) {
                Some(dim) if dim == dimension => claimed_for_target = true,
                Some(_) => claimed_for_other = true,
                None => claimed_for_target = true,
            }
        }

        claimed_for_other && !claimed_for_target
    }

    /// Returns `true` when `track` is explicitly claimed exclusively by `dimension` rules.
    pub fn is_track_exclusive_to_dimension(
        &self,
        track: &SoundtrackTrack,
        base_dir: &Path,
        dimension: DimensionId,
    ) -> bool {
        let mut claimed_for_dim = false;
        let mut claimed_elsewhere = false;

        for rule in &self.rules {
            if !rule_explicitly_references_track(rule, track, base_dir) {
                continue;
            }
            match rule_effective_dimension(rule) {
                Some(dim) if dim == dimension => claimed_for_dim = true,
                _ => claimed_elsewhere = true,
            }
        }

        claimed_for_dim && !claimed_elsewhere
    }

    /// Resolves the highest-priority Overworld rule matching `biome`.
    pub fn resolve_pool(
        &self,
        biome: Option<Biome>,
        tracks: &[SoundtrackTrack],
        base_dir: &Path,
    ) -> Option<(Vec<(usize, f32)>, Option<(f32, f32)>)> {
        self.resolve_pool_for_dimension(DimensionId::Overworld, biome, tracks, base_dir)
    }

    /// Resolves the highest-priority rule matching `(dimension, biome)` that yields at least one playable track.
    /// Returns `(weighted_track_indices, gap_seconds_override)`.
    pub fn resolve_pool_for_dimension(
        &self,
        dimension: DimensionId,
        biome: Option<Biome>,
        tracks: &[SoundtrackTrack],
        base_dir: &Path,
    ) -> Option<(Vec<(usize, f32)>, Option<(f32, f32)>)> {
        for rule in &self.rules {
            if let Some(req_dim) = rule.dimension {
                if req_dim != dimension {
                    continue;
                }
            }
            let matches = match &rule.trigger {
                PlaylistTrigger::Any => true,
                PlaylistTrigger::Dimension(dim) => *dim == dimension,
                PlaylistTrigger::Biome(biomes) => {
                    dimension == DimensionId::Overworld
                        && biome.is_some_and(|current| biomes.contains(&current))
                }
                PlaylistTrigger::Event(_) => false,
            };
            if !matches {
                continue;
            }

            let mut pool: Vec<(usize, f32)> = Vec::new();
            for entry in &rule.tracks {
                let norm = normalize_track_ref(&entry.file);
                let is_wildcard = norm == "*";
                for (idx, track) in tracks.iter().enumerate() {
                    if !is_track_playable(track) {
                        continue;
                    }
                    if is_wildcard
                        && self.is_track_exclusive_to_other_dimension(track, base_dir, dimension)
                    {
                        continue;
                    }
                    if track_matches_ref(track, base_dir, &norm) {
                        if let Some(existing) = pool.iter_mut().find(|(i, _)| *i == idx) {
                            existing.1 += entry.weight;
                        } else {
                            pool.push((idx, entry.weight));
                        }
                    }
                }
            }

            if !pool.is_empty() {
                return Some((pool, rule.gap_seconds.or(self.default_gap_seconds)));
            }
        }
        None
    }

    /// Selects a weighted track index from `pool` using `rand_01` in `[0.0, 1.0)`,
    /// avoiding `last_played` whenever more than one distinct track is available.
    pub fn pick_weighted_track(
        pool: &[(usize, f32)],
        last_played: Option<usize>,
        rand_01: f32,
    ) -> Option<usize> {
        if pool.is_empty() {
            return None;
        }
        let filtered: Vec<(usize, f32)> = if pool.len() > 1 {
            let without_last: Vec<(usize, f32)> = pool
                .iter()
                .copied()
                .filter(|(idx, _)| Some(*idx) != last_played)
                .collect();
            if without_last.is_empty() {
                pool.to_vec()
            } else {
                without_last
            }
        } else {
            pool.to_vec()
        };

        let total_weight: f32 = filtered.iter().map(|(_, w)| *w).sum();
        if total_weight <= 0.0 || !total_weight.is_finite() {
            return Some(filtered[0].0);
        }
        let target = rand_01.clamp(0.0, 0.999_999) * total_weight;
        let mut accum = 0.0f32;
        for &(idx, weight) in &filtered {
            accum += weight;
            if target < accum {
                return Some(idx);
            }
        }
        Some(filtered.last().unwrap().0)
    }
}
