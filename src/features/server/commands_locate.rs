//! Obsługa komendy `/locate <biome|structure> <nazwa>` oraz rozłożone na ticki wyszukiwanie biomów (`tick_locate_jobs`).
//! Brak ładowania chunków i brak platformowych `#[cfg]`.

use crate::core::i18n::t_fmt;
use crate::features::world::{
    locate_nearest_structure, BiomeQuery, BiomeSearchJob, BiomeSearchStep, DimensionId,
    StructureKind, DEFAULT_BIOME_RADIUS_BLOCKS, DEFAULT_STRUCTURE_RADIUS_CHUNKS,
};

use super::core::ServerCore;

pub(super) const LOCATE_COOLDOWN_SECS: f64 = 3.0;
pub(super) const BIOME_SAMPLES_PER_TICK: usize = 512;

#[derive(Clone, Debug)]
pub(super) struct ActiveLocateJob {
    pub job: BiomeSearchJob,
    pub label: String,
}

fn dimension_label(dim: DimensionId) -> &'static str {
    match dim {
        DimensionId::Overworld => "Overworld",
        DimensionId::Rether => "Rether",
    }
}

pub(super) fn cmd_locate(core: &mut ServerCore, sender_id: Option<u32>, args: &[&str]) {
    if args.len() < 2 {
        core.send_system(sender_id, t_fmt("cmd.locate.usage", &[]));
        return;
    }

    if let Some(pid) = sender_id {
        if let Some(&until) = core.locate_cooldowns.get(&pid) {
            if core.sim_time < until {
                let rem = format!("{:.1}", (until - core.sim_time).max(0.1));
                core.send_system(sender_id, t_fmt("cmd.locate.cooldown", &[&rem]));
                return;
            }
        }
    }

    let (origin_x, origin_z, dim) = match sender_id {
        Some(pid) => match core.players.get(&pid) {
            Some(p) => (
                p.x.floor() as i32,
                p.z.floor() as i32,
                DimensionId::from_u8(p.dimension),
            ),
            None => return,
        },
        None => (
            core.config.spawn_pos.0.floor() as i32,
            core.config.spawn_pos.2.floor() as i32,
            DimensionId::Overworld,
        ),
    };

    let category = args[0].to_ascii_lowercase();
    let target_raw = args[1];

    match category.as_str() {
        "structure" | "struct" => {
            let Some(kind) = StructureKind::parse(target_raw) else {
                core.send_system(
                    sender_id,
                    t_fmt("cmd.locate.unknown_structure", &[target_raw]),
                );
                return;
            };
            if kind.dimension() != dim {
                core.send_system(
                    sender_id,
                    t_fmt(
                        "cmd.locate.wrong_dim_structure",
                        &[kind.id(), dimension_label(dim)],
                    ),
                );
                return;
            }
            if let Some(pid) = sender_id {
                core.locate_cooldowns
                    .insert(pid, core.sim_time + LOCATE_COOLDOWN_SECS);
            }
            let max_blocks = DEFAULT_STRUCTURE_RADIUS_CHUNKS * 16;
            if let Some(pt) = locate_nearest_structure(
                dim,
                origin_x,
                origin_z,
                core.world.seed,
                kind,
                DEFAULT_STRUCTURE_RADIUS_CHUNKS,
            ) {
                let x_s = pt.x.to_string();
                let y_s = pt.y.map_or_else(|| "~".to_string(), |v| v.to_string());
                let z_s = pt.z.to_string();
                let dist_s = (pt.distance.round() as i32).to_string();
                core.send_system(
                    sender_id,
                    t_fmt(
                        "cmd.locate.found_structure",
                        &[kind.id(), &x_s, &y_s, &z_s, &dist_s],
                    ),
                );
            } else {
                let rad_s = max_blocks.to_string();
                core.send_system(
                    sender_id,
                    t_fmt("cmd.locate.not_found_structure", &[kind.id(), &rad_s]),
                );
            }
        }
        "biome" => {
            let Some(query) = BiomeQuery::parse(target_raw) else {
                core.send_system(sender_id, t_fmt("cmd.locate.unknown_biome", &[target_raw]));
                return;
            };
            if query.dimension() != dim {
                core.send_system(
                    sender_id,
                    t_fmt(
                        "cmd.locate.wrong_dim_biome",
                        &[query.id(), dimension_label(dim)],
                    ),
                );
                return;
            }
            if let Some(pid) = sender_id {
                core.locate_cooldowns
                    .insert(pid, core.sim_time + LOCATE_COOLDOWN_SECS);
            }

            let mut job = BiomeSearchJob::new(
                dim,
                query,
                core.world.seed,
                origin_x,
                origin_z,
                DEFAULT_BIOME_RADIUS_BLOCKS,
            );
            // Run one initial slice immediately so nearby biomes respond on the same tick.
            match job.step(BIOME_SAMPLES_PER_TICK) {
                BiomeSearchStep::Found(pt) => {
                    send_biome_found(core, sender_id, query.id(), pt.x, pt.z, pt.distance);
                }
                BiomeSearchStep::NotFound { radius_blocks } => {
                    let rad_s = radius_blocks.to_string();
                    core.send_system(
                        sender_id,
                        t_fmt("cmd.locate.not_found_biome", &[query.id(), &rad_s]),
                    );
                }
                BiomeSearchStep::InProgress => {
                    core.send_system(
                        sender_id,
                        t_fmt("cmd.locate.searching_biome", &[query.id()]),
                    );
                    core.active_locate_jobs.insert(
                        sender_id,
                        ActiveLocateJob {
                            job,
                            label: query.id().to_string(),
                        },
                    );
                }
            }
        }
        _ => {
            core.send_system(sender_id, t_fmt("cmd.locate.usage", &[]));
        }
    }
}

pub(super) fn tick_locate_jobs(core: &mut ServerCore) {
    if core.active_locate_jobs.is_empty() {
        return;
    }
    let keys: Vec<Option<u32>> = core.active_locate_jobs.keys().copied().collect();
    let mut finished = Vec::new();

    for key in keys {
        if let Some(pid) = key {
            if !core.players.contains_key(&pid) {
                finished.push((key, None));
                continue;
            }
        }
        if let Some(active) = core.active_locate_jobs.get_mut(&key) {
            match active.job.step(BIOME_SAMPLES_PER_TICK) {
                BiomeSearchStep::InProgress => {}
                BiomeSearchStep::Found(pt) => {
                    finished.push((key, Some(Ok((active.label.clone(), pt.x, pt.z, pt.distance)))));
                }
                BiomeSearchStep::NotFound { radius_blocks } => {
                    finished.push((key, Some(Err((active.label.clone(), radius_blocks)))));
                }
            }
        }
    }

    for (key, outcome) in finished {
        core.active_locate_jobs.remove(&key);
        match outcome {
            Some(Ok((label, x, z, dist))) => send_biome_found(core, key, &label, x, z, dist),
            Some(Err((label, radius_blocks))) => {
                let rad_s = radius_blocks.to_string();
                core.send_system(key, t_fmt("cmd.locate.not_found_biome", &[&label, &rad_s]));
            }
            None => {}
        }
    }
}

fn send_biome_found(
    core: &mut ServerCore,
    target: Option<u32>,
    label: &str,
    x: i32,
    z: i32,
    distance: f32,
) {
    let x_s = x.to_string();
    let z_s = z.to_string();
    let dist_s = (distance.round() as i32).to_string();
    core.send_system(
        target,
        t_fmt("cmd.locate.found_biome", &[label, &x_s, &z_s, &dist_s]),
    );
}
