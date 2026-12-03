//! Collects mob ambience, movement and damage sounds from authoritative simulation.
//! Emits dimension-scoped sound events only to players within hearing range.

use std::collections::HashMap;

use crate::core::math::Vec3;
use crate::features::entities::{Mob, MobKind, MobSoundCue};
use crate::features::net::protocol::{ServerPacket, WORLD_EVENT_MOB_SOUND};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};
use super::world_store::ServerWorld;

type MobSoundEvent = (MobKind, Vec3, MobSoundCue);

pub(super) fn collect_mob_sound_events(
    mobs: &mut [Mob],
    previous_walk_phases: &HashMap<u32, f32>,
    world: &ServerWorld,
    dim: DimensionId,
) -> Vec<MobSoundEvent> {
    let mut sounds = Vec::new();
    for mob in mobs {
        let pos = mob.center_pos();
        if let Some(sound) = mob.pending_sound.take() {
            if let Some(cue) = MobSoundCue::from_sound(mob.kind, sound) {
                sounds.push((mob.kind, pos, cue));
            } else {
                crate::log_warn!(
                    "AUDIO",
                    "Ignoring unsupported mob sound {:?} for {:?}",
                    sound,
                    mob.kind
                );
            }
        }
        let crossed_step = mob.on_ground
            && previous_walk_phases.get(&mob.id).is_some_and(|previous| {
                (previous / std::f32::consts::PI).floor()
                    < (mob.walk_phase / std::f32::consts::PI).floor()
            });
        if crossed_step && !mob.is_dead {
            let below = (mob.pos - Vec3::new(0.0, 0.1, 0.0)).floor_to_ivec();
            let sound = crate::audio::SoundId::from_block_step(world.get_block(dim, below));
            if let Some(cue) = MobSoundCue::from_sound(mob.kind, sound) {
                sounds.push((mob.kind, pos, cue));
            }
        }
    }
    sounds
}

pub(super) fn emit_mob_sound_events(
    core: &mut ServerCore,
    dim: DimensionId,
    sounds: Vec<MobSoundEvent>,
) {
    let dim_id = dim.to_u8();
    for (kind, pos, cue) in sounds {
        let listeners: Vec<u32> = core
            .players
            .values()
            .filter(|player| {
                !player.is_dead
                    && player.dimension == dim_id
                    && (Vec3::new(player.x, player.y, player.z) - pos).length_sq() <= 32.0 * 32.0
            })
            .map(|player| player.id)
            .collect();
        let param = kind as u32 | ((cue as u32) << 8);
        for player_id in listeners {
            core.emit(ServerOutgoing::ToPlayer(
                player_id,
                ServerPacket::WorldEvent {
                    event_kind: WORLD_EVENT_MOB_SOUND,
                    dimension: dim_id,
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    param,
                },
            ));
        }
    }
}
