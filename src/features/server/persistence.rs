//! Persystencja świata serwera (`WorldPersistence`): katalog `world/` dla serwera dedykowanego, slot `RUSTCRAFT9` dla SP oraz tryb `Memory`.

use std::path::{Path, PathBuf};

use crate::features::world::{
    decode_chunk_payload, encode_chunk_payload, save_path, Chunk, DimensionId, World,
    WorldGeneratorType,
};

const LEVEL_MAGIC: &[u8; 8] = b"RCWORLD1";
const CHUNK_MAGIC: &[u8; 6] = b"RCCHK1";

#[derive(Clone, Debug)]
pub enum WorldPersistence {
    Directory(PathBuf),
    SaveSlot(u8),
    Memory,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelMeta {
    pub seed: u32,
    pub generator_type: WorldGeneratorType,
    pub spawn_pos: (f32, f32, f32),
    pub time_of_day: f32,
    pub weather_type: u8,
    pub weather_timer: f32,
}

impl WorldPersistence {
    pub fn load_level_meta(&self) -> Option<LevelMeta> {
        match self {
            Self::Directory(root) => load_dir_level_meta(&root.join("level.dat")),
            Self::SaveSlot(slot) => {
                let path = save_path(*slot);
                let world = World::load(&path).ok()?;
                Some(LevelMeta {
                    seed: world.seed,
                    generator_type: world.generator_type,
                    spawn_pos: (
                        world.player_position.x,
                        world.player_position.y,
                        world.player_position.z,
                    ),
                    time_of_day: world.time_of_day,
                    weather_type: 0,
                    weather_timer: world.weather.timer,
                })
            }
            Self::Memory => None,
        }
    }

    pub fn save_level_meta(&self, meta: &LevelMeta) -> Result<(), String> {
        match self {
            Self::Directory(root) => save_dir_level_meta(&root.join("level.dat"), meta),
            Self::SaveSlot(_) | Self::Memory => Ok(()),
        }
    }

    pub fn load_chunk(&self, dim: DimensionId, cx: i32, cz: i32) -> Option<Chunk> {
        match self {
            Self::Directory(root) => {
                let path = chunk_file_path(root, dim, cx, cz);
                let bytes = std::fs::read(path).ok()?;
                if bytes.len() <= CHUNK_MAGIC.len() || &bytes[..CHUNK_MAGIC.len()] != CHUNK_MAGIC {
                    return None;
                }
                let (blocks, biomes) = decode_chunk_payload(&bytes[CHUNK_MAGIC.len()..]).ok()?;
                Some(Chunk::new_with_biomes(cx, cz, blocks, biomes, true))
            }
            Self::SaveSlot(_) | Self::Memory => None,
        }
    }

    pub fn save_chunk(&self, dim: DimensionId, chunk: &Chunk) -> Result<(), String> {
        match self {
            Self::Directory(root) => {
                let path = chunk_file_path(root, dim, chunk.cx, chunk.cz);
                let payload = encode_chunk_payload(&chunk.blocks, &chunk.biomes)?;
                let mut bytes = Vec::with_capacity(CHUNK_MAGIC.len() + payload.len());
                bytes.extend_from_slice(CHUNK_MAGIC);
                bytes.extend_from_slice(&payload);
                atomic_write(&path, &bytes)
            }
            Self::SaveSlot(_) | Self::Memory => Ok(()),
        }
    }

    pub fn load_save_slot_world(slot: u8) -> Result<World, String> {
        World::load(&save_path(slot))
    }

    pub fn save_world_slot(slot: u8, world: &World) -> Result<(), String> {
        world.save(&save_path(slot))
    }
}

fn chunk_file_path(root: &Path, dim: DimensionId, cx: i32, cz: i32) -> PathBuf {
    let dir = match dim {
        DimensionId::Overworld => "overworld",
        DimensionId::Rether => "rether",
    };
    root.join(dir).join(format!("c.{cx}.{cz}.rc"))
}

fn load_dir_level_meta(path: &Path) -> Option<LevelMeta> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 30 || &bytes[0..8] != LEVEL_MAGIC {
        return None;
    }
    let seed = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let generator_type = if bytes[12] == 1 {
        WorldGeneratorType::Superflat
    } else {
        WorldGeneratorType::Default
    };
    let spawn_x = f32::from_le_bytes(bytes[13..17].try_into().ok()?);
    let spawn_y = f32::from_le_bytes(bytes[17..21].try_into().ok()?);
    let spawn_z = f32::from_le_bytes(bytes[21..25].try_into().ok()?);
    let time_of_day = f32::from_le_bytes(bytes[25..29].try_into().ok()?);
    let weather_type = bytes[29].min(2);
    let weather_timer = if bytes.len() >= 34 {
        f32::from_le_bytes(bytes[30..34].try_into().ok()?)
    } else {
        900.0
    };
    if ![spawn_x, spawn_y, spawn_z, time_of_day, weather_timer]
        .iter()
        .all(|v| v.is_finite())
    {
        return None;
    }
    Some(LevelMeta {
        seed,
        generator_type,
        spawn_pos: (spawn_x, spawn_y, spawn_z),
        time_of_day,
        weather_type,
        weather_timer,
    })
}

fn save_dir_level_meta(path: &Path, meta: &LevelMeta) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(34);
    bytes.extend_from_slice(LEVEL_MAGIC);
    bytes.extend_from_slice(&meta.seed.to_le_bytes());
    bytes.push(match meta.generator_type {
        WorldGeneratorType::Default => 0,
        WorldGeneratorType::Superflat => 1,
    });
    bytes.extend_from_slice(&meta.spawn_pos.0.to_le_bytes());
    bytes.extend_from_slice(&meta.spawn_pos.1.to_le_bytes());
    bytes.extend_from_slice(&meta.spawn_pos.2.to_le_bytes());
    bytes.extend_from_slice(&meta.time_of_day.to_le_bytes());
    bytes.push(meta.weather_type.min(2));
    bytes.extend_from_slice(&meta.weather_timer.to_le_bytes());
    atomic_write(path, &bytes)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create '{}': {e}", parent.display()))?;
    }
    let tmp = path.with_extension("rc.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Could not write '{}': {e}", tmp.display()))?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|e2| {
            let _ = std::fs::remove_file(&tmp);
            format!("Could not rename '{}' -> '{}': {err} / {e2}", tmp.display(), path.display())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::blocks::BlockId;

    #[test]
    fn directory_persistence_roundtrips_level_meta_and_chunks() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "rustcraft_dir_persist_{}_{}",
            std::process::id(),
            unique
        ));
        let p = WorldPersistence::Directory(root.clone());

        let meta = LevelMeta {
            seed: 987654,
            generator_type: WorldGeneratorType::Default,
            spawn_pos: (12.5, 67.0, -4.5),
            time_of_day: 240.0,
            weather_type: 1,
            weather_timer: 180.0,
        };
        p.save_level_meta(&meta).unwrap();
        assert_eq!(p.load_level_meta(), Some(meta));

        let mut ow = Chunk::generate_for_dimension(1, -2, 987654, WorldGeneratorType::Default, DimensionId::Overworld);
        ow.set_local(3, 25, 4, BlockId::DiamondBlock);
        p.save_chunk(DimensionId::Overworld, &ow).unwrap();
        let ow_loaded = p.load_chunk(DimensionId::Overworld, 1, -2).unwrap();
        assert_eq!(ow_loaded.get_local(3, 25, 4), BlockId::DiamondBlock);
        assert_eq!(ow_loaded.biomes.as_ref(), ow.biomes.as_ref());

        let mut re = Chunk::generate_for_dimension(0, 0, 987654, WorldGeneratorType::Default, DimensionId::Rether);
        re.set_local(5, 30, 5, BlockId::Glowstone);
        p.save_chunk(DimensionId::Rether, &re).unwrap();
        let re_loaded = p.load_chunk(DimensionId::Rether, 0, 0).unwrap();
        assert_eq!(re_loaded.get_local(5, 30, 5), BlockId::Glowstone);

        let _ = std::fs::remove_dir_all(&root);
    }
}
