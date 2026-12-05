//! JSON-driven soundtrack playlist schema, validation, and weighted biome rule selection.
//! Pure platform-agnostic logic with zero `#[cfg]` gates; invalid JSON or unknown entries warn and fall back cleanly.

use std::path::Path;

use crate::engine::modding::parse_json_value_root;
use crate::features::modding::json::JsonNode;
use crate::features::world::Biome;

use super::types::SoundtrackTrack;

pub const PLAYLIST_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum PlaylistTrigger {
    Any,
    Biome(Vec<Biome>),
    /// Forward-compatible trigger variant for future event-driven rules (e.g. night, rain, boss, menu).
    Event(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistTrackEntry {
    pub file: String,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistRule {
    pub id: String,
    pub priority: i32,
    pub trigger: PlaylistTrigger,
    pub tracks: Vec<PlaylistTrackEntry>,
    pub gap_seconds: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistConfig {
    pub version: u32,
    pub default_gap_seconds: Option<(f32, f32)>,
    pub rules: Vec<PlaylistRule>,
}

fn parse_gap_pair(node: &JsonNode, context: &str) -> Option<(f32, f32)> {
    let arr = node.as_array()?;
    if arr.len() < 2 {
        crate::log_warn!(
            "SOUNDTRACK",
            "Ignoring malformed gap_seconds in {} (expected [min, max])",
            context
        );
        return None;
    }
    let min_v = arr[0].as_f32()?;
    let max_v = arr[1].as_f32()?;
    if !min_v.is_finite() || !max_v.is_finite() || min_v < 0.0 || max_v < min_v {
        crate::log_warn!(
            "SOUNDTRACK",
            "Ignoring invalid gap_seconds [{}, {}] in {}",
            min_v,
            max_v,
            context
        );
        return None;
    }
    Some((min_v.max(0.5), max_v.max(min_v.max(0.5))))
}

fn normalize_track_ref(raw: &str) -> String {
    raw.trim().replace('\\', "/").to_ascii_lowercase()
}

fn track_matches_ref(track: &SoundtrackTrack, base_dir: &Path, normalized_ref: &str) -> bool {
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

impl PlaylistConfig {
    /// Parses and validates a JSON playlist template.
    /// Unknown biomes, invalid track weights, and unknown triggers log warnings and are skipped without failing.
    pub fn parse(json_str: &str) -> Result<Self, String> {
        let root = parse_json_value_root(json_str)?;
        let obj = root
            .as_object()
            .ok_or_else(|| "playlist root must be a JSON object".to_string())?;

        let version = obj
            .get("version")
            .and_then(|v| v.as_f32())
            .map(|v| v.round() as u32)
            .unwrap_or(PLAYLIST_SCHEMA_VERSION);
        if version != PLAYLIST_SCHEMA_VERSION {
            return Err(format!(
                "unsupported playlist schema version {} (expected {})",
                version, PLAYLIST_SCHEMA_VERSION
            ));
        }

        let default_gap_seconds = obj
            .get("default_gap_seconds")
            .and_then(|n| parse_gap_pair(n, "playlist root"));

        let rules_arr = obj
            .get("rules")
            .and_then(|r| r.as_array())
            .ok_or_else(|| "playlist missing 'rules' array".to_string())?;

        let mut rules: Vec<(usize, PlaylistRule)> = Vec::new();
        for (rule_idx, rule_node) in rules_arr.iter().enumerate() {
            let Some(rule_obj) = rule_node.as_object() else {
                crate::log_warn!(
                    "SOUNDTRACK",
                    "Skipping playlist rule #{} because it is not a JSON object",
                    rule_idx
                );
                continue;
            };

            let id = rule_obj
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| format!("rule_{rule_idx}"));

            let priority = rule_obj
                .get("priority")
                .and_then(|v| v.as_f32())
                .filter(|v| v.is_finite())
                .map(|v| v.round() as i32)
                .unwrap_or(0);

            let Some(trigger_obj) = rule_obj.get("trigger").and_then(|v| v.as_object()) else {
                crate::log_warn!(
                    "SOUNDTRACK",
                    "Skipping playlist rule '{}': missing trigger object",
                    id
                );
                continue;
            };

            let trigger_type = trigger_obj
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();

            let trigger = match trigger_type.as_str() {
                "any" => PlaylistTrigger::Any,
                "biome" => {
                    let Some(biomes_arr) = trigger_obj.get("biomes").and_then(|v| v.as_array()) else {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping biome playlist rule '{}': missing 'biomes' array",
                            id
                        );
                        continue;
                    };
                    let mut parsed_biomes = Vec::new();
                    for b_node in biomes_arr {
                        let Some(b_str) = b_node.as_str() else {
                            crate::log_warn!(
                                "SOUNDTRACK",
                                "Skipping non-string biome entry in playlist rule '{}'",
                                id
                            );
                            continue;
                        };
                        match Biome::from_name(b_str) {
                            Some(biome) => {
                                if !parsed_biomes.contains(&biome) {
                                    parsed_biomes.push(biome);
                                }
                            }
                            None => {
                                crate::log_warn!(
                                    "SOUNDTRACK",
                                    "Unknown biome '{}' in playlist rule '{}' — skipping",
                                    b_str,
                                    id
                                );
                            }
                        }
                    }
                    if parsed_biomes.is_empty() {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping playlist rule '{}': no valid biomes remained",
                            id
                        );
                        continue;
                    }
                    PlaylistTrigger::Biome(parsed_biomes)
                }
                "event" => {
                    let event_name = trigger_obj
                        .get("event")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if event_name.is_empty() {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping event playlist rule '{}': missing 'event' name",
                            id
                        );
                        continue;
                    }
                    PlaylistTrigger::Event(event_name)
                }
                other => {
                    crate::log_warn!(
                        "SOUNDTRACK",
                        "Unknown trigger type '{}' in playlist rule '{}' — skipping",
                        other,
                        id
                    );
                    continue;
                }
            };

            let Some(tracks_arr) = rule_obj.get("tracks").and_then(|v| v.as_array()) else {
                crate::log_warn!(
                    "SOUNDTRACK",
                    "Skipping playlist rule '{}': missing 'tracks' array",
                    id
                );
                continue;
            };

            let mut tracks = Vec::new();
            for t_node in tracks_arr {
                if let Some(file_str) = t_node.as_str() {
                    let trimmed = file_str.trim();
                    if !trimmed.is_empty() {
                        tracks.push(PlaylistTrackEntry {
                            file: trimmed.to_string(),
                            weight: 1.0,
                        });
                    }
                } else if let Some(t_obj) = t_node.as_object() {
                    let Some(file_str) = t_obj.get("file").and_then(|v| v.as_str()) else {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping malformed track entry in playlist rule '{}': missing 'file'",
                            id
                        );
                        continue;
                    };
                    let trimmed = file_str.trim();
                    let weight = t_obj
                        .get("weight")
                        .and_then(|v| v.as_f32())
                        .unwrap_or(1.0);
                    if trimmed.is_empty() || !weight.is_finite() || weight <= 0.0 {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping invalid track '{}' (weight={}) in playlist rule '{}'",
                            trimmed,
                            weight,
                            id
                        );
                        continue;
                    }
                    tracks.push(PlaylistTrackEntry {
                        file: trimmed.to_string(),
                        weight,
                    });
                } else {
                    crate::log_warn!(
                        "SOUNDTRACK",
                        "Skipping unsupported track entry in playlist rule '{}'",
                        id
                    );
                }
            }

            if tracks.is_empty() {
                crate::log_warn!(
                    "SOUNDTRACK",
                    "Skipping playlist rule '{}': no valid tracks",
                    id
                );
                continue;
            }

            let gap_seconds = rule_obj
                .get("gap_seconds")
                .and_then(|n| parse_gap_pair(n, &format!("rule '{id}'")));

            rules.push((
                rule_idx,
                PlaylistRule {
                    id,
                    priority,
                    trigger,
                    tracks,
                    gap_seconds,
                },
            ));
        }

        // Highest priority first; preserve JSON declaration order on equal priority.
        rules.sort_by(|a, b| b.1.priority.cmp(&a.1.priority).then_with(|| a.0.cmp(&b.0)));

        Ok(Self {
            version,
            default_gap_seconds,
            rules: rules.into_iter().map(|(_, r)| r).collect(),
        })
    }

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

    /// Resolves the highest-priority rule matching `biome` that yields at least one playable track.
    /// Returns `(weighted_track_indices, gap_seconds_override)`.
    pub fn resolve_pool(
        &self,
        biome: Option<Biome>,
        tracks: &[SoundtrackTrack],
        base_dir: &Path,
    ) -> Option<(Vec<(usize, f32)>, Option<(f32, f32)>)> {
        for rule in &self.rules {
            let matches = match &rule.trigger {
                PlaylistTrigger::Any => true,
                PlaylistTrigger::Biome(biomes) => {
                    biome.is_some_and(|current| biomes.contains(&current))
                }
                PlaylistTrigger::Event(_) => false,
            };
            if !matches {
                continue;
            }

            let mut pool: Vec<(usize, f32)> = Vec::new();
            for entry in &rule.tracks {
                let norm = normalize_track_ref(&entry.file);
                for (idx, track) in tracks.iter().enumerate() {
                    if !is_track_playable(track) {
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
