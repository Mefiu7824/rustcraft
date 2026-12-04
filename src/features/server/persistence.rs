//! Persystencja świata serwera (`WorldPersistence`): katalog `world/` dla serwera dedykowanego, slot `RUSTCRAFT11` dla SP oraz tryb `Memory`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::core::math::IVec3;
use crate::features::net::protocol::{PortalFrameEntry, PortalLinkEntry, MAX_SYNCED_PORTALS};
use crate::features::world::{
    decode_chunk_payload, decode_world_entities, encode_chunk_payload, encode_world_entities,
    save_path, ChestData, Chunk, DimensionId, FurnaceData, SavedWorldEntities, WeatherType, World,
    WorldGeneratorType,
};

use super::persistence_containers::{load_dir_containers, save_dir_containers};
use super::portals::portal_link_to_entry;

const LEVEL_MAGIC: &[u8; 8] = b"RCWORLD1";
const CHUNK_MAGIC_V1: &[u8; 6] = b"RCCHK1";
const CHUNK_MAGIC: &[u8; 6] = b"RCCHK2";
const PORTALS_MAGIC: &[u8; 6] = b"RCPRT1";
const ENTITIES_FILE_MAGIC: &[u8; 6] = b"RCENT1";
const PORTAL_FRAME_BYTES: usize = 1 + 5 * 4 + 1;
const PORTAL_LINK_BYTES: usize = 4 + 2 * PORTAL_FRAME_BYTES;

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
                    weather_type: match world.weather.current_type {
                        WeatherType::Clear => 0,
                        WeatherType::Rain => 1,
                        WeatherType::Thunder => 2,
                    },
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
                if bytes.len() <= CHUNK_MAGIC.len()
                    || (&bytes[..CHUNK_MAGIC.len()] != CHUNK_MAGIC
                        && &bytes[..CHUNK_MAGIC_V1.len()] != CHUNK_MAGIC_V1)
                {
                    return None;
                }
                let (blocks, biomes, fluid_meta) =
                    decode_chunk_payload(&bytes[CHUNK_MAGIC.len()..]).ok()?;
                let mut chunk = Chunk::new_with_biomes(cx, cz, blocks, biomes, true);
                chunk.fluid_meta = fluid_meta.map(std::sync::Arc::new);
                Some(chunk)
            }
            Self::SaveSlot(_) | Self::Memory => None,
        }
    }

    pub fn save_chunk(&self, dim: DimensionId, chunk: &Chunk) -> Result<(), String> {
        self.save_chunk_parts(
            dim,
            chunk.cx,
            chunk.cz,
            &chunk.blocks,
            &chunk.biomes,
            chunk.fluid_meta.as_deref().map(Vec::as_slice),
            None,
        )
    }

    pub fn save_chunk_parts(
        &self,
        dim: DimensionId,
        cx: i32,
        cz: i32,
        blocks: &[u8],
        biomes: &[u8; 256],
        fluid_meta: Option<&[u8]>,
        precompressed: Option<&[u8]>,
    ) -> Result<(), String> {
        match self {
            Self::Directory(root) => {
                let path = chunk_file_path(root, dim, cx, cz);
                let encoded;
                let payload = if let Some(cached) = precompressed {
                    cached
                } else {
                    encoded = encode_chunk_payload(blocks, biomes, fluid_meta)?;
                    &encoded
                };
                let mut bytes = Vec::with_capacity(CHUNK_MAGIC.len() + payload.len());
                bytes.extend_from_slice(CHUNK_MAGIC);
                bytes.extend_from_slice(payload);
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

    pub fn load_portals(&self) -> Option<(u32, Vec<PortalLinkEntry>)> {
        match self {
            Self::Directory(root) => load_dir_portals(&root.join("portals.dat")),
            Self::SaveSlot(slot) => {
                let world = World::load(&save_path(*slot)).ok()?;
                let entries = world
                    .portals
                    .iter()
                    .take(MAX_SYNCED_PORTALS)
                    .map(portal_link_to_entry)
                    .collect();
                Some((world.next_portal_id.max(1), entries))
            }
            Self::Memory => None,
        }
    }

    pub fn save_portals(
        &self,
        next_portal_id: u32,
        portals: &[PortalLinkEntry],
    ) -> Result<(), String> {
        match self {
            Self::Directory(root) => {
                save_dir_portals(&root.join("portals.dat"), next_portal_id, portals)
            }
            Self::SaveSlot(_) | Self::Memory => Ok(()),
        }
    }

    pub fn load_containers(
        &self,
    ) -> (
        HashMap<(DimensionId, IVec3), ChestData>,
        HashMap<(DimensionId, IVec3), FurnaceData>,
    ) {
        match self {
            Self::Directory(root) => load_dir_containers(&root.join("containers.dat")),
            Self::SaveSlot(_) | Self::Memory => (HashMap::new(), HashMap::new()),
        }
    }

    pub fn save_containers(
        &self,
        chests: &HashMap<(DimensionId, IVec3), ChestData>,
        furnaces: &HashMap<(DimensionId, IVec3), FurnaceData>,
    ) -> Result<(), String> {
        match self {
            Self::Directory(root) => {
                save_dir_containers(&root.join("containers.dat"), chests, furnaces)
            }
            Self::SaveSlot(_) | Self::Memory => Ok(()),
        }
    }

    pub fn load_entities(&self) -> SavedWorldEntities {
        match self {
            Self::Directory(root) => load_dir_entities(&root.join("entities.dat")),
            Self::SaveSlot(_) | Self::Memory => SavedWorldEntities::default(),
        }
    }

    pub fn save_entities(&self, entities: &SavedWorldEntities) -> Result<(), String> {
        match self {
            Self::Directory(root) => save_dir_entities(&root.join("entities.dat"), entities),
            Self::SaveSlot(_) | Self::Memory => Ok(()),
        }
    }
}

fn load_dir_entities(path: &Path) -> SavedWorldEntities {
    let Ok(bytes) = std::fs::read(path) else {
        return SavedWorldEntities::default();
    };
    if bytes.len() < ENTITIES_FILE_MAGIC.len()
        || &bytes[..ENTITIES_FILE_MAGIC.len()] != ENTITIES_FILE_MAGIC
    {
        return SavedWorldEntities::default();
    }
    let mut cursor = ENTITIES_FILE_MAGIC.len();
    decode_world_entities(&bytes, &mut cursor).unwrap_or_default()
}

fn save_dir_entities(path: &Path, entities: &SavedWorldEntities) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(ENTITIES_FILE_MAGIC.len() + 64);
    bytes.extend_from_slice(ENTITIES_FILE_MAGIC);
    encode_world_entities(&mut bytes, entities);
    atomic_write(path, &bytes)
}



fn encode_frame(buf: &mut Vec<u8>, f: &PortalFrameEntry) {
    buf.push(f.dimension);
    buf.extend_from_slice(&f.origin_x.to_le_bytes());
    buf.extend_from_slice(&f.origin_y.to_le_bytes());
    buf.extend_from_slice(&f.origin_z.to_le_bytes());
    buf.extend_from_slice(&f.width.to_le_bytes());
    buf.extend_from_slice(&f.height.to_le_bytes());
    buf.push(f.axis);
}

fn decode_frame(bytes: &[u8]) -> Option<PortalFrameEntry> {
    if bytes.len() < PORTAL_FRAME_BYTES {
        return None;
    }
    Some(PortalFrameEntry {
        dimension: bytes[0],
        origin_x: i32::from_le_bytes(bytes[1..5].try_into().ok()?),
        origin_y: i32::from_le_bytes(bytes[5..9].try_into().ok()?),
        origin_z: i32::from_le_bytes(bytes[9..13].try_into().ok()?),
        width: i32::from_le_bytes(bytes[13..17].try_into().ok()?),
        height: i32::from_le_bytes(bytes[17..21].try_into().ok()?),
        axis: bytes[21],
    })
}

fn load_dir_portals(path: &Path) -> Option<(u32, Vec<PortalLinkEntry>)> {
    let bytes = std::fs::read(path).ok()?;
    let hdr = PORTALS_MAGIC.len() + 6;
    if bytes.len() < hdr || &bytes[..PORTALS_MAGIC.len()] != PORTALS_MAGIC {
        return None;
    }
    let next_id = u32::from_le_bytes(bytes[6..10].try_into().ok()?).max(1);
    let count = (u16::from_le_bytes(bytes[10..12].try_into().ok()?) as usize).min(MAX_SYNCED_PORTALS);
    let mut off = hdr;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if off + PORTAL_LINK_BYTES > bytes.len() {
            break;
        }
        let id = u32::from_le_bytes(bytes[off..off + 4].try_into().ok()?);
        let ow = decode_frame(&bytes[off + 4..off + 4 + PORTAL_FRAME_BYTES])?;
        let re = decode_frame(
            &bytes[off + 4 + PORTAL_FRAME_BYTES..off + PORTAL_LINK_BYTES],
        )?;
        out.push(PortalLinkEntry {
            id,
            overworld: ow,
            rether: re,
        });
        off += PORTAL_LINK_BYTES;
    }
    Some((next_id, out))
}

fn save_dir_portals(
    path: &Path,
    next_portal_id: u32,
    portals: &[PortalLinkEntry],
) -> Result<(), String> {
    let count = portals.len().min(MAX_SYNCED_PORTALS);
    let mut bytes = Vec::with_capacity(PORTALS_MAGIC.len() + 6 + count * PORTAL_LINK_BYTES);
    bytes.extend_from_slice(PORTALS_MAGIC);
    bytes.extend_from_slice(&next_portal_id.max(1).to_le_bytes());
    bytes.extend_from_slice(&(count as u16).to_le_bytes());
    for link in &portals[..count] {
        bytes.extend_from_slice(&link.id.to_le_bytes());
        encode_frame(&mut bytes, &link.overworld);
        encode_frame(&mut bytes, &link.rether);
    }
    atomic_write(path, &bytes)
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

pub(super) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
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

        let entry = PortalLinkEntry {
            id: 3,
            overworld: PortalFrameEntry {
                dimension: 0,
                origin_x: 8,
                origin_y: 40,
                origin_z: 8,
                width: 2,
                height: 3,
                axis: 0,
            },
            rether: PortalFrameEntry {
                dimension: 1,
                origin_x: 1,
                origin_y: 24,
                origin_z: 1,
                width: 2,
                height: 3,
                axis: 0,
            },
        };
        p.save_portals(4, &[entry]).unwrap();
        let (next_id, loaded_portals) = p.load_portals().unwrap();
        assert_eq!(next_id, 4);
        assert_eq!(loaded_portals, vec![entry]);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fluid_levels_survive_chunk_serialization_and_disk_persistence() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "rustcraft_fluid_persist_{}_{}",
            std::process::id(),
            unique
        ));
        let p = WorldPersistence::Directory(root.clone());

        let mut chunk = Chunk::generate_for_dimension(
            0,
            0,
            1234,
            WorldGeneratorType::Default,
            DimensionId::Overworld,
        );
        chunk.set_local(4, 30, 5, BlockId::Water);
        chunk.set_fluid_meta(4, 30, 5, Chunk::pack_fluid_meta(4, true));
        chunk.set_local(4, 29, 5, BlockId::Water);
        chunk.set_fluid_meta(4, 29, 5, Chunk::pack_fluid_meta(8, false));
        p.save_chunk(DimensionId::Overworld, &chunk).unwrap();

        let reloaded = p.load_chunk(DimensionId::Overworld, 0, 0).unwrap();
        assert_eq!(reloaded.fluid_level_at(4, 30, 5), 4);
        assert!(reloaded.is_falling_fluid_at(4, 30, 5));
        assert_eq!(reloaded.fluid_level_at(4, 29, 5), 8);
        assert!(!reloaded.is_falling_fluid_at(4, 29, 5));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn directory_persistence_roundtrips_entities_with_villager_trades_items_and_arrows() {
        use crate::core::math::Vec3;
        use crate::features::player::trading::TradeOffer;
        use crate::features::player::ItemStack;
        use crate::features::world::{SavedArrow, SavedItemEntity, SavedMob};

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "rustcraft_ent_persist_{}_{}",
            std::process::id(),
            unique
        ));
        let p = WorldPersistence::Directory(root.clone());

        let entities = SavedWorldEntities {
            mobs: vec![SavedMob {
                dimension: DimensionId::Overworld,
                id: 7,
                kind: 6,
                pos: Vec3::new(10.5, 42.0, -3.25),
                velocity: Vec3::new(0.1, 0.0, -0.2),
                yaw: 1.25,
                health: 18.0,
                is_baby: false,
                age: 120.0,
                wool_color: 4,
                is_sheared: true,
                fish_variant: 2,
                villager_profession: 3,
                home_pos: Some(Vec3::new(8.0, 42.0, 0.0)),
                in_love: 0.0,
                breed_cooldown: 45.0,
                trades: vec![TradeOffer {
                    cost_a: ItemStack::new(BlockId::Emerald, 3),
                    cost_b: None,
                    result: ItemStack::new(BlockId::Bread, 6),
                    uses: 2,
                    max_uses: 12,
                }],
            }],
            items: vec![SavedItemEntity {
                dimension: DimensionId::Rether,
                pos: Vec3::new(2.0, 24.5, 4.0),
                vel: Vec3::new(0.0, 1.0, 0.0),
                block: BlockId::Glowstone,
                count: 5,
                pickup_delay: 0.2,
                age: 14.0,
            }],
            arrows: vec![SavedArrow {
                dimension: DimensionId::Overworld,
                pos: Vec3::new(5.5, 41.2, 7.1),
                vel: Vec3::new(0.0, 0.0, 0.0),
                shooter_is_player: true,
                in_ground: true,
                stuck_block: Some(IVec3::new(5, 41, 7)),
                lifetime: 4.5,
                damage: 6.0,
            }],
        };

        p.save_entities(&entities).unwrap();
        let loaded = p.load_entities();
        assert_eq!(loaded, entities);

        let _ = std::fs::remove_dir_all(&root);
    }
}
