//! JSON-driven soundtrack playlist schema and validation (biomes, dimensions, events).
//! Pure platform-agnostic logic with zero `#[cfg]` gates; invalid JSON or unknown entries warn and fall back cleanly.

use crate::engine::modding::parse_json_value_root;
use crate::features::modding::json::JsonNode;
use crate::features::world::{Biome, DimensionId};

pub const PLAYLIST_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum PlaylistTrigger {
    Any,
    Biome(Vec<Biome>),
    Dimension(DimensionId),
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
    pub dimension: Option<DimensionId>,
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

fn parse_dimension_name(raw: &str) -> Option<DimensionId> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "overworld" | "ow" => Some(DimensionId::Overworld),
        "rether" | "nether" => Some(DimensionId::Rether),
        _ => None,
    }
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

            let explicit_dimension = match rule_obj.get("dimension").and_then(|v| v.as_str()) {
                Some(dim_str) => match parse_dimension_name(dim_str) {
                    Some(d) => Some(d),
                    None => {
                        crate::log_warn!(
                            "SOUNDTRACK",
                            "Skipping playlist rule '{}': unknown dimension '{}'",
                            id,
                            dim_str
                        );
                        continue;
                    }
                },
                None => None,
            };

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
                "dimension" => {
                    let dim_str = trigger_obj
                        .get("dimension")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    match parse_dimension_name(dim_str) {
                        Some(dim) => PlaylistTrigger::Dimension(dim),
                        None => {
                            crate::log_warn!(
                                "SOUNDTRACK",
                                "Skipping dimension playlist rule '{}': invalid dimension '{}'",
                                id,
                                dim_str
                            );
                            continue;
                        }
                    }
                }
                "biome" => {
                    let Some(biomes_arr) = trigger_obj.get("biomes").and_then(|v| v.as_array())
                    else {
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

            let dimension = explicit_dimension.or(match &trigger {
                PlaylistTrigger::Dimension(dim) => Some(*dim),
                _ => None,
            });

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
                    dimension,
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
}
