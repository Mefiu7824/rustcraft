//! Binary world save/load serialization (`RUSTCRAFT1`..`RUSTCRAFT11`) and checked slice readers.
//! Serializes compressed chunks, overrides, fluids, tile entities, extended player state, entities, and dimension/portal data.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::player::{GameMode, ItemStack, SavedPlayerData};

use super::biome::WorldGeneratorType;
use super::chunk::{
    decode_chunk_payload, encode_chunk_payload, upgrade_legacy_64_column_array, Chunk,
    LEGACY_CHUNK_BLOCKS_LEN,
};
use super::codec_entities::{
    decode_player_ext, decode_world_entities, encode_player_ext, encode_world_entities,
};
use super::constants::{CHUNK_SIZE_X, CHUNK_SIZE_Y, CHUNK_SIZE_Z};
use super::dimension::DimensionId;
use super::portals::{PortalAxis, PortalFrame, PortalLink};
use super::streaming::{WorldLoadStage, WorldSaveStage};
use super::tile_entity::{ChestData, FurnaceData};
use super::weather::{LightningStrike, WeatherType};
use super::world_state::World;

const WEATHER_SAVE_MAGIC: &[u8; 4] = b"WTH1";

impl World {
    pub fn save(&self, path: &str) -> Result<(), String> {
        self.save_with_progress(path, |_| {})
    }

    pub fn save_with_progress<F>(&self, path: &str, mut on_progress: F) -> Result<(), String>
    where
        F: FnMut(WorldSaveStage),
    {
        crate::log_info!("SAVE", "Serializing world '{}' (seed: {}, mode: {:?}, type: {:?}, dim: {:?}, chunks: {}, portals: {}) to '{}'", self.name, self.seed, self.gamemode, self.generator_type, self.active_dimension, self.chunks.len(), self.portals.len(), path);
        let total_chunks = self.chunks.len() + self.other_dim.chunks.len();
        let mut encoded_chunks = 0usize;
        if total_chunks > 0 {
            on_progress(WorldSaveStage::SavingChunks {
                done: 0,
                total: total_chunks,
            });
        }
        let mut bytes = Vec::with_capacity(64 + self.chunks.len() * 512);
        bytes.extend_from_slice(b"RUSTCRAFT11");
        bytes.extend_from_slice(&self.seed.to_le_bytes());
        bytes.push(self.gamemode.to_u8());
        bytes.push(self.generator_type.to_u8());

        let name_bytes = self.name.as_bytes();
        let name_len = name_bytes.len().min(255) as u8;
        bytes.push(name_len);
        bytes.extend_from_slice(&name_bytes[..name_len as usize]);

        for f in [self.player_position.x, self.player_position.y, self.player_position.z] {
            bytes.extend_from_slice(&f.to_le_bytes());
        }

        bytes.extend_from_slice(&(self.chunks.len() as u32).to_le_bytes());
        for chunk in self.chunks.values() {
            let payload = encode_chunk_payload(
                &chunk.blocks,
                &chunk.biomes,
                chunk.fluid_meta.as_deref().map(Vec::as_slice),
            )?;
            bytes.extend_from_slice(&chunk.cx.to_le_bytes());
            bytes.extend_from_slice(&chunk.cz.to_le_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&payload);
            encoded_chunks += 1;
            if encoded_chunks == 1 || encoded_chunks % 4 == 0 || encoded_chunks == total_chunks {
                on_progress(WorldSaveStage::SavingChunks {
                    done: encoded_chunks,
                    total: total_chunks,
                });
            }
        }

        let push_pos = |b: &mut Vec<u8>, pos: &IVec3| {
            b.extend_from_slice(&pos.x.to_le_bytes());
            b.extend_from_slice(&pos.y.to_le_bytes());
            b.extend_from_slice(&pos.z.to_le_bytes());
        };
        let push_item = |b: &mut Vec<u8>, item: &Option<ItemStack>| {
            if let Some(s) = item {
                b.extend_from_slice(&[s.block.to_u8(), s.count]);
                b.extend_from_slice(&s.durability.to_le_bytes());
            } else {
                b.extend_from_slice(&[0, 0, 0, 0]);
            }
        };

        // DLACZEGO: RUSTCRAFT11 stores full fluid_meta (level + falling bit) inside each compressed chunk payload.
        bytes.extend_from_slice(&0u32.to_le_bytes());

        bytes.extend_from_slice(&(self.chests.len() as u32).to_le_bytes());
        for (pos, chest) in &self.chests {
            push_pos(&mut bytes, pos);
            for item in &chest.items { push_item(&mut bytes, item); }
        }

        bytes.extend_from_slice(&(self.furnaces.len() as u32).to_le_bytes());
        for (pos, furnace) in &self.furnaces {
            push_pos(&mut bytes, pos);
            for s in [&furnace.input, &furnace.fuel, &furnace.output] { push_item(&mut bytes, s); }
            for f in [furnace.burn_time_remaining, furnace.burn_time_total, furnace.cook_progress] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
        }

        if let Some(ref p) = self.saved_player {
            bytes.push(1);
            for f in [p.health, p.max_health, p.hunger, p.max_hunger, p.saturation, p.exhaustion, p.air] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
            bytes.push(p.selected_hotbar_slot);
            for item in p.hotbar.iter().chain(p.main.iter()).chain(p.armor.iter()).chain(std::iter::once(&p.offhand)) {
                push_item(&mut bytes, item);
            }
        } else {
            bytes.push(0);
        }

        let override_count: usize = self.block_overrides.values().map(HashMap::len).sum();
        bytes.extend_from_slice(&(override_count as u32).to_le_bytes());
        for overrides in self.block_overrides.values() {
            for (pos, &block) in overrides {
                bytes.extend_from_slice(&pos.x.to_le_bytes());
                bytes.extend_from_slice(&pos.y.to_le_bytes());
                bytes.extend_from_slice(&pos.z.to_le_bytes());
                bytes.push(block);
            }
        }

        // Version 9: multi-dimension state, other_dim storage, and seamless portals
        bytes.push(self.active_dimension.to_u8());
        bytes.push(self.other_dim.dimension.to_u8());

        bytes.extend_from_slice(&(self.other_dim.chunks.len() as u32).to_le_bytes());
        for chunk in self.other_dim.chunks.values() {
            let payload = encode_chunk_payload(
                &chunk.blocks,
                &chunk.biomes,
                chunk.fluid_meta.as_deref().map(Vec::as_slice),
            )?;
            bytes.extend_from_slice(&chunk.cx.to_le_bytes());
            bytes.extend_from_slice(&chunk.cz.to_le_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&payload);
            encoded_chunks += 1;
            if encoded_chunks == 1 || encoded_chunks % 4 == 0 || encoded_chunks == total_chunks {
                on_progress(WorldSaveStage::SavingChunks {
                    done: encoded_chunks,
                    total: total_chunks,
                });
            }
        }

        on_progress(WorldSaveStage::SerializingData);

        // Fluid metadata is persisted inside compressed chunk payloads in RUSTCRAFT11.
        bytes.extend_from_slice(&0u32.to_le_bytes());

        bytes.extend_from_slice(&(self.other_dim.chests.len() as u32).to_le_bytes());
        for (pos, chest) in &self.other_dim.chests {
            push_pos(&mut bytes, pos);
            for item in &chest.items { push_item(&mut bytes, item); }
        }

        bytes.extend_from_slice(&(self.other_dim.furnaces.len() as u32).to_le_bytes());
        for (pos, furnace) in &self.other_dim.furnaces {
            push_pos(&mut bytes, pos);
            for s in [&furnace.input, &furnace.fuel, &furnace.output] { push_item(&mut bytes, s); }
            for f in [furnace.burn_time_remaining, furnace.burn_time_total, furnace.cook_progress] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
        }

        let other_override_count: usize = self.other_dim.block_overrides.values().map(HashMap::len).sum();
        bytes.extend_from_slice(&(other_override_count as u32).to_le_bytes());
        for overrides in self.other_dim.block_overrides.values() {
            for (pos, &block) in overrides {
                push_pos(&mut bytes, pos);
                bytes.push(block);
            }
        }

        bytes.extend_from_slice(&self.next_portal_id.to_le_bytes());
        bytes.extend_from_slice(&(self.portals.len() as u32).to_le_bytes());
        let push_frame = |b: &mut Vec<u8>, f: &PortalFrame| {
            b.push(f.dimension.to_u8());
            push_pos(b, &f.origin);
            b.extend_from_slice(&f.width.to_le_bytes());
            b.extend_from_slice(&f.height.to_le_bytes());
            b.push(f.axis.to_u8());
        };
        for link in &self.portals {
            bytes.extend_from_slice(&link.id.to_le_bytes());
            push_frame(&mut bytes, &link.overworld);
            push_frame(&mut bytes, &link.rether);
        }

        bytes.extend_from_slice(WEATHER_SAVE_MAGIC);
        bytes.extend_from_slice(&self.time_of_day.to_le_bytes());
        bytes.push(match self.weather.current_type {
            WeatherType::Clear => 0,
            WeatherType::Rain => 1,
            WeatherType::Thunder => 2,
        });
        for value in [
            self.weather.timer,
            self.weather.rain_strength,
            self.weather.thunder_strength,
            self.weather.lightning_timer,
            self.weather.lightning_flash,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&self.weather.network_rng_state().to_le_bytes());
        bytes.extend_from_slice(&(self.weather.active_lightning.len() as u32).to_le_bytes());
        for bolt in &self.weather.active_lightning {
            for value in [bolt.pos.x, bolt.pos.y, bolt.pos.z, bolt.timer, bolt.max_duration] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.extend_from_slice(&bolt.seed.to_le_bytes());
        }

        encode_player_ext(&mut bytes, &self.saved_player);
        encode_world_entities(&mut bytes, &self.saved_entities);
        if let Some(spawn) = self.world_spawn {
            bytes.extend_from_slice(b"RCSPN1");
            bytes.extend_from_slice(&spawn.x.to_le_bytes());
            bytes.extend_from_slice(&spawn.y.to_le_bytes());
            bytes.extend_from_slice(&spawn.z.to_le_bytes());
        }

        on_progress(WorldSaveStage::WritingFile);
        crate::platform::storage::write_file(std::path::Path::new(path), &bytes)
            .map_err(|e| format!("failed to save world: {e}"))
    }

    pub fn load(path: &str) -> Result<Self, String> {
        Self::load_with_progress(path, |_| {})
    }

    pub fn load_with_progress<F>(path: &str, mut on_progress: F) -> Result<Self, String>
    where
        F: FnMut(WorldLoadStage),
    {
        crate::log_info!("SAVE", "Loading world from file '{}'...", path);
        on_progress(WorldLoadStage::ReadingSaveFile);
        let bytes = crate::platform::storage::read_file(std::path::Path::new(path))
            .map_err(|e| format!("failed to read world file: {e}"))?;
        let mut cursor = 0usize;
        let version = if bytes.starts_with(b"RUSTCRAFT11") {
            cursor += 11;
            11
        } else if bytes.starts_with(b"RUSTCRAFT10") {
            cursor += 11;
            10
        } else {
            match read_bytes(&bytes, &mut cursor, 10)? {
                b"RUSTCRAFT1" => 1,
                b"RUSTCRAFT2" => 2,
                b"RUSTCRAFT3" => 3,
                b"RUSTCRAFT4" => 4,
                b"RUSTCRAFT5" => 5,
                b"RUSTCRAFT6" => 6,
                b"RUSTCRAFT7" => 7,
                b"RUSTCRAFT8" => 8,
                b"RUSTCRAFT9" => 9,
                _ => return Err("unknown world file format".to_owned()),
            }
        };

        let read_u32 = |c: &mut usize| -> Result<u32, String> { Ok(u32::from_le_bytes(read_bytes(&bytes, c, 4)?.try_into().unwrap())) };
        let read_i32 = |c: &mut usize| -> Result<i32, String> { Ok(i32::from_le_bytes(read_bytes(&bytes, c, 4)?.try_into().unwrap())) };
        let read_f32 = |c: &mut usize| -> Result<f32, String> { Ok(f32::from_le_bytes(read_bytes(&bytes, c, 4)?.try_into().unwrap())) };
        let read_item = |c: &mut usize| -> Option<ItemStack> {
            if version >= 10 {
                read_bytes(&bytes, c, 4).ok().and_then(|ib| {
                    (ib[0] > 0 && ib[1] > 0).then(|| {
                        let dur = u16::from_le_bytes([ib[2], ib[3]]);
                        ItemStack::with_durability(BlockId::from_u8(ib[0]), ib[1], dur)
                    })
                })
            } else {
                read_bytes(&bytes, c, 2).ok().and_then(|ib| (ib[0] > 0 && ib[1] > 0).then(|| ItemStack::new(BlockId::from_u8(ib[0]), ib[1])))
            }
        };

        let seed = read_u32(&mut cursor)?;
        let (gamemode, generator_type, name) = if version >= 8 {
            let gm = GameMode::from_u8(read_bytes(&bytes, &mut cursor, 1)?[0]);
            let gen = WorldGeneratorType::from_u8(read_bytes(&bytes, &mut cursor, 1)?[0]);
            let name_len = read_bytes(&bytes, &mut cursor, 1)?[0] as usize;
            let name_str = if name_len > 0 { String::from_utf8_lossy(read_bytes(&bytes, &mut cursor, name_len)?).to_string() } else { format!("World {}", seed) };
            (gm, gen, name_str)
        } else if version >= 4 {
            let gm = GameMode::from_u8(read_bytes(&bytes, &mut cursor, 1)?[0]);
            let name_len = read_bytes(&bytes, &mut cursor, 1)?[0] as usize;
            let name_str = if name_len > 0 { String::from_utf8_lossy(read_bytes(&bytes, &mut cursor, name_len)?).to_string() } else { format!("World {}", seed) };
            (gm, WorldGeneratorType::Default, name_str)
        } else {
            (GameMode::Survival, WorldGeneratorType::Default, format!("World {}", seed))
        };

        let player_position = if version >= 2 {
            Vec3::new(read_f32(&mut cursor)?, read_f32(&mut cursor)?, read_f32(&mut cursor)?)
        } else {
            Self::find_spawn_position_for_type(seed, generator_type)
        };

        let chunk_count = read_u32(&mut cursor)? as usize;
        let expected_len = (CHUNK_SIZE_X * CHUNK_SIZE_Y * CHUNK_SIZE_Z) as usize;
        let mut world = if version >= 9 && chunk_count > 0 {
            Self::new_empty_with_generator(seed, generator_type, player_position)
        } else {
            Self::new_with_generator_progress(seed, generator_type, &mut on_progress)
        };
        world.name = name;
        world.gamemode = gamemode;
        world.generator_type = generator_type;
        world.player_position = player_position;
        if version >= 9 {
            world.chunks.clear();
            world.torches.clear();
            world.ruststone_lights.clear();
            world.chest_positions.clear();
            world.spatial_index.clear();
            world.chest_animations.clear();
        }

        if chunk_count > 0 {
            on_progress(WorldLoadStage::DecodingChunks {
                done: 0,
                total: chunk_count,
            });
        }

        let mut corrupt_active_chunks: Vec<(i32, i32)> = Vec::new();
        for chunk_idx in 0..chunk_count {
            if chunk_idx == 0 || (chunk_idx + 1) % 4 == 0 || chunk_idx + 1 == chunk_count {
                on_progress(WorldLoadStage::DecodingChunks {
                    done: chunk_idx + 1,
                    total: chunk_count,
                });
            }
            let (cx, cz, payload_len) = (
                read_i32(&mut cursor)?,
                read_i32(&mut cursor)?,
                read_u32(&mut cursor)? as usize,
            );
            if version >= 11 {
                let payload = read_bytes(&bytes, &mut cursor, payload_len)?;
                match decode_chunk_payload(payload) {
                    Ok((blocks, biomes, fluid_meta)) => {
                        let chunk = Chunk::from_arcs_with_fluid_meta(
                            cx,
                            cz,
                            Arc::new(blocks),
                            Arc::new(biomes),
                            fluid_meta.map(Arc::new),
                            true,
                        );
                        world.index_chunk_lights(&chunk);
                        world.chunks.insert((cx, cz), chunk);
                    }
                    Err(err) => {
                        crate::log_error!(
                            "SAVE",
                            "Corrupt active chunk ({}, {}) in '{}': {}; regenerating from seed",
                            cx,
                            cz,
                            path,
                            err
                        );
                        corrupt_active_chunks.push((cx, cz));
                    }
                }
            } else {
                let raw_slice = read_bytes(&bytes, &mut cursor, payload_len)?;
                let blocks = if payload_len == expected_len {
                    raw_slice.to_vec()
                } else if payload_len == LEGACY_CHUNK_BLOCKS_LEN {
                    upgrade_legacy_64_column_array(raw_slice)
                } else {
                    return Err("invalid chunk data length in world file".to_owned());
                };
                let biomes = Chunk::compute_biomes(cx, cz, world.seed, world.generator_type);
                let chunk = Chunk::new_with_biomes(cx, cz, blocks, biomes, true);
                world.index_chunk_lights(&chunk);
                world.chunks.insert((cx, cz), chunk);
            }
        }

        if version >= 3 {
            let fluid_count = read_u32(&mut cursor)? as usize;
            for _ in 0..fluid_count {
                let pos = IVec3::new(read_i32(&mut cursor)?, read_i32(&mut cursor)?, read_i32(&mut cursor)?);
                let level = read_bytes(&bytes, &mut cursor, 1)?[0].clamp(1, 8);
                world.set_fluid_level(pos, level);
            }
        }

        if version >= 5 && bytes.len() > cursor {
            if let Ok(chest_count) = read_u32(&mut cursor) {
                for _ in 0..chest_count {
                    if let (Ok(x), Ok(y), Ok(z)) = (read_i32(&mut cursor), read_i32(&mut cursor), read_i32(&mut cursor)) {
                        let mut chest = ChestData::new();
                        for slot in &mut chest.items { *slot = read_item(&mut cursor); }
                        world.chests.insert(IVec3::new(x, y, z), chest);
                    }
                }
            }
            if let Ok(furnace_count) = read_u32(&mut cursor) {
                for _ in 0..furnace_count {
                    if let (Ok(x), Ok(y), Ok(z)) = (read_i32(&mut cursor), read_i32(&mut cursor), read_i32(&mut cursor)) {
                        let mut furnace = FurnaceData::new();
                        for slot in [&mut furnace.input, &mut furnace.fuel, &mut furnace.output] { *slot = read_item(&mut cursor); }
                        if let (Ok(rem), Ok(tot), Ok(prog)) = (read_f32(&mut cursor), read_f32(&mut cursor), read_f32(&mut cursor)) {
                            furnace.burn_time_remaining = rem;
                            furnace.burn_time_total = tot;
                            furnace.cook_progress = prog;
                        }
                        world.furnaces.insert(IVec3::new(x, y, z), furnace);
                    }
                }
            }
        }

        if version >= 6 && bytes.len() > cursor {
            if let Ok(has_p) = read_bytes(&bytes, &mut cursor, 1) {
                if has_p[0] == 1 {
                    if let (Ok(health), Ok(max_health), Ok(hunger), Ok(max_hunger), Ok(saturation), Ok(exhaustion), Ok(air), Ok(slot)) = (
                        read_f32(&mut cursor), read_f32(&mut cursor), read_f32(&mut cursor), read_f32(&mut cursor),
                                                                                                                                          read_f32(&mut cursor), read_f32(&mut cursor), read_f32(&mut cursor), read_bytes(&bytes, &mut cursor, 1)
                    ) {
                        let mut hotbar = [None; 10];
                        for s in &mut hotbar { *s = read_item(&mut cursor); }
                        let mut main = [None; 27];
                        for s in &mut main { *s = read_item(&mut cursor); }
                        let mut armor = [None; 4];
                        for s in &mut armor { *s = read_item(&mut cursor); }
                        let offhand = read_item(&mut cursor);

                        world.saved_player = Some(SavedPlayerData {
                            health,
                            max_health,
                            hunger,
                            max_hunger,
                            saturation,
                            exhaustion,
                            air,
                            selected_hotbar_slot: slot[0],
                            hotbar,
                            main,
                            armor,
                            offhand,
                            held_item: None,
                            spawn_point: None,
                            fire_timer: 0.0,
                            jump_boost_amplifier: None,
                            jump_boost_timer: 0.0,
                        });
                    }
                }
            }
        }

        if version >= 7 {
            let override_count = read_u32(&mut cursor)? as usize;
            let max_count = bytes.len().saturating_sub(cursor) / 13;
            if override_count > max_count {
                return Err("invalid block override count in world file".to_owned());
            }
            for _ in 0..override_count {
                let pos = IVec3::new(
                    read_i32(&mut cursor)?,
                                     read_i32(&mut cursor)?,
                                     read_i32(&mut cursor)?,
                );
                let block = read_bytes(&bytes, &mut cursor, 1)?[0];
                let (cx, cz, _, _) = Self::world_to_chunk(pos.x, pos.z);
                world
                .block_overrides
                .entry((cx, cz))
                .or_default()
                .insert(pos, block);
            }
        } else {
            for (&(cx, cz), chunk) in &world.chunks {
                let generated = Chunk::generate(cx, cz, world.seed);
                for y in 0..CHUNK_SIZE_Y {
                    for z in 0..CHUNK_SIZE_Z {
                        for x in 0..CHUNK_SIZE_X {
                            let index = Chunk::index(x, y, z);
                            if chunk.blocks[index] != generated.blocks[index] {
                                world
                                .block_overrides
                                .entry((cx, cz))
                                .or_default()
                                .insert(
                                    IVec3::new(cx * CHUNK_SIZE_X + x, y, cz * CHUNK_SIZE_Z + z),
                                        chunk.blocks[index],
                                );
                            }
                        }
                    }
                }
            }
        }
        if version >= 9 && bytes.len() > cursor {
            world.active_dimension = DimensionId::from_u8(read_bytes(&bytes, &mut cursor, 1)?[0]);
            world.other_dim.dimension = DimensionId::from_u8(read_bytes(&bytes, &mut cursor, 1)?[0]);

            for (cx, cz) in corrupt_active_chunks.drain(..) {
                let mut chunk = Chunk::generate_for_dimension(
                    cx,
                    cz,
                    world.seed,
                    world.generator_type,
                    world.active_dimension,
                );
                world.apply_block_overrides(&mut chunk);
                world.index_chunk_lights(&chunk);
                world.chunks.insert((cx, cz), chunk);
            }

            let other_chunk_count = read_u32(&mut cursor)? as usize;
            let mut corrupt_other_chunks: Vec<(i32, i32)> = Vec::new();
            for _ in 0..other_chunk_count {
                let (cx, cz, payload_len) = (
                    read_i32(&mut cursor)?,
                    read_i32(&mut cursor)?,
                    read_u32(&mut cursor)? as usize,
                );
                if version >= 11 {
                    let payload = read_bytes(&bytes, &mut cursor, payload_len)?;
                    match decode_chunk_payload(payload) {
                        Ok((blocks, biomes, fluid_meta)) => {
                            let chunk = Chunk::from_arcs_with_fluid_meta(
                                cx,
                                cz,
                                Arc::new(blocks),
                                Arc::new(biomes),
                                fluid_meta.map(Arc::new),
                                true,
                            );
                            world.other_dim.index_chunk_lights(&chunk);
                            world.other_dim.chunks.insert((cx, cz), chunk);
                        }
                        Err(err) => {
                            crate::log_error!(
                                "SAVE",
                                "Corrupt {:?} chunk ({}, {}) in '{}': {}; regenerating from seed",
                                world.other_dim.dimension,
                                cx,
                                cz,
                                path,
                                err
                            );
                            corrupt_other_chunks.push((cx, cz));
                        }
                    }
                } else {
                    let blocks = if payload_len == expected_len {
                        read_bytes(&bytes, &mut cursor, payload_len)?.to_vec()
                    } else if payload_len == LEGACY_CHUNK_BLOCKS_LEN {
                        let legacy = read_bytes(&bytes, &mut cursor, payload_len)?;
                        upgrade_legacy_64_column_array(legacy)
                    } else {
                        return Err("invalid other_dim chunk data length in world file".to_owned());
                    };
                    let biomes = Chunk::compute_biomes(cx, cz, world.seed, world.generator_type);
                    let chunk = Chunk::new_with_biomes(cx, cz, blocks, biomes, true);
                    world.other_dim.index_chunk_lights(&chunk);
                    world.other_dim.chunks.insert((cx, cz), chunk);
                }
            }

            let other_fluid_count = read_u32(&mut cursor)? as usize;
            for _ in 0..other_fluid_count {
                let pos = IVec3::new(read_i32(&mut cursor)?, read_i32(&mut cursor)?, read_i32(&mut cursor)?);
                let level = read_bytes(&bytes, &mut cursor, 1)?[0].clamp(1, 8);
                if (pos.y as u32) < CHUNK_SIZE_Y as u32 {
                    let (cx, cz, lx, lz) = Self::world_to_chunk(pos.x, pos.z);
                    if let Some(chunk) = world.other_dim.chunks.get_mut(&(cx, cz)) {
                        chunk.set_fluid_meta(lx, pos.y, lz, Chunk::pack_fluid_meta(level, false));
                    }
                }
            }

            let other_chest_count = read_u32(&mut cursor)? as usize;
            for _ in 0..other_chest_count {
                let pos = IVec3::new(read_i32(&mut cursor)?, read_i32(&mut cursor)?, read_i32(&mut cursor)?);
                let mut chest = ChestData::new();
                for slot in &mut chest.items { *slot = read_item(&mut cursor); }
                world.other_dim.chests.insert(pos, chest);
            }

            let other_furnace_count = read_u32(&mut cursor)? as usize;
            for _ in 0..other_furnace_count {
                let pos = IVec3::new(read_i32(&mut cursor)?, read_i32(&mut cursor)?, read_i32(&mut cursor)?);
                let mut furnace = FurnaceData::new();
                for slot in [&mut furnace.input, &mut furnace.fuel, &mut furnace.output] { *slot = read_item(&mut cursor); }
                furnace.burn_time_remaining = read_f32(&mut cursor)?;
                furnace.burn_time_total = read_f32(&mut cursor)?;
                furnace.cook_progress = read_f32(&mut cursor)?;
                world.other_dim.furnaces.insert(pos, furnace);
            }

            let other_override_count = read_u32(&mut cursor)? as usize;
            for _ in 0..other_override_count {
                let pos = IVec3::new(read_i32(&mut cursor)?, read_i32(&mut cursor)?, read_i32(&mut cursor)?);
                let block = read_bytes(&bytes, &mut cursor, 1)?[0];
                let (cx, cz, _, _) = Self::world_to_chunk(pos.x, pos.z);
                world.other_dim.block_overrides.entry((cx, cz)).or_default().insert(pos, block);
            }

            for (cx, cz) in corrupt_other_chunks {
                let mut chunk = Chunk::generate_for_dimension(
                    cx,
                    cz,
                    world.seed,
                    world.generator_type,
                    world.other_dim.dimension,
                );
                world.other_dim.apply_block_overrides(&mut chunk);
                world.other_dim.index_chunk_lights(&chunk);
                world.other_dim.chunks.insert((cx, cz), chunk);
            }

            world.next_portal_id = read_u32(&mut cursor)?;
            let portal_count = read_u32(&mut cursor)? as usize;
            for _ in 0..portal_count {
                let id = read_u32(&mut cursor)?;
                let read_frame = |c: &mut usize| -> Result<PortalFrame, String> {
                    let dim = DimensionId::from_u8(read_bytes(&bytes, c, 1)?[0]);
                    let origin = IVec3::new(read_i32(c)?, read_i32(c)?, read_i32(c)?);
                    let width = read_i32(c)?;
                    let height = read_i32(c)?;
                    let axis = PortalAxis::from_u8(read_bytes(&bytes, c, 1)?[0]);
                    Ok(PortalFrame { dimension: dim, origin, width, height, axis })
                };
                let overworld = read_frame(&mut cursor)?;
                let rether = read_frame(&mut cursor)?;
                world.portals.push(PortalLink { id, overworld, rether });
            }
        }

        if version >= 10 && cursor < bytes.len() {
            if read_bytes(&bytes, &mut cursor, WEATHER_SAVE_MAGIC.len())? != WEATHER_SAVE_MAGIC {
                return Err("invalid world weather extension".to_owned());
            }

            let time_of_day = read_f32(&mut cursor)?;
            let current_type = match read_bytes(&bytes, &mut cursor, 1)?[0] {
                0 => WeatherType::Clear,
                1 => WeatherType::Rain,
                2 => WeatherType::Thunder,
                _ => return Err("invalid weather type in world file".to_owned()),
            };
            let timer = read_f32(&mut cursor)?;
            let rain_strength = read_f32(&mut cursor)?;
            let thunder_strength = read_f32(&mut cursor)?;
            let lightning_timer = read_f32(&mut cursor)?;
            let lightning_flash = read_f32(&mut cursor)?;
            let rng_state =
                u64::from_le_bytes(read_bytes(&bytes, &mut cursor, 8)?.try_into().unwrap());
            let lightning_count = read_u32(&mut cursor)? as usize;
            if lightning_count > 64 || lightning_count > bytes.len().saturating_sub(cursor) / 24 {
                return Err("invalid active lightning count in world file".to_owned());
            }

            let in_unit_range = |value: f32| value.is_finite() && (0.0..=1.0).contains(&value);
            if !time_of_day.is_finite()
                || !(0.0..480.0).contains(&time_of_day)
                || !timer.is_finite()
                || timer < 0.0
                || !in_unit_range(rain_strength)
                || !in_unit_range(thunder_strength)
                || !lightning_timer.is_finite()
                || lightning_timer < 0.0
                || !in_unit_range(lightning_flash)
            {
                return Err("invalid weather state in world file".to_owned());
            }

            let mut active_lightning = Vec::with_capacity(lightning_count);
            for _ in 0..lightning_count {
                let pos = Vec3::new(read_f32(&mut cursor)?, read_f32(&mut cursor)?, read_f32(&mut cursor)?);
                let timer = read_f32(&mut cursor)?;
                let max_duration = read_f32(&mut cursor)?;
                let seed = read_u32(&mut cursor)?;
                if !pos.x.is_finite()
                    || !pos.y.is_finite()
                    || !pos.z.is_finite()
                    || !timer.is_finite()
                    || !max_duration.is_finite()
                    || timer <= 0.0
                    || max_duration <= 0.0
                    || timer > max_duration
                {
                    return Err("invalid lightning strike in world file".to_owned());
                }
                active_lightning.push(LightningStrike {
                    pos,
                    timer,
                    max_duration,
                    seed,
                });
            }

            world.set_authoritative_time(time_of_day);
            world.weather.set_network_state(
                current_type,
                timer,
                rain_strength,
                thunder_strength,
                lightning_timer,
                lightning_flash,
                rng_state,
                active_lightning,
            );
        }

        if version >= 11 && cursor < bytes.len() {
            decode_player_ext(&bytes, &mut cursor, &mut world.saved_player)?;
            if cursor < bytes.len() {
                world.saved_entities = decode_world_entities(&bytes, &mut cursor)?;
            }
            if bytes.len().saturating_sub(cursor) >= 18 && &bytes[cursor..cursor + 6] == b"RCSPN1" {
                cursor += 6;
                let sx = read_f32(&mut cursor)?;
                let sy = read_f32(&mut cursor)?;
                let sz = read_f32(&mut cursor)?;
                if sx.is_finite() && sy.is_finite() && sz.is_finite() {
                    world.world_spawn = Some(Vec3::new(sx, sy, sz));
                }
            }
        }
        if version >= 10 && cursor != bytes.len() {
            return Err("unexpected trailing data in world file".to_owned());
        }

        crate::log_info!("SAVE", "Successfully loaded world '{}' (seed: {}, mode: {:?}, dim: {:?}, chunks: {}, portals: {}, mobs: {}, items: {}, arrows: {})", world.name, world.seed, world.gamemode, world.active_dimension, world.chunks.len(), world.portals.len(), world.saved_entities.mobs.len(), world.saved_entities.items.len(), world.saved_entities.arrows.len());
        Ok(world)
    }
}

pub(crate) fn read_bytes<'a>(bytes: &'a [u8], cursor: &mut usize, count: usize) -> Result<&'a [u8], String> {
    if bytes.len().saturating_sub(*cursor) < count {
        return Err("corrupted world file".to_owned());
    }
    let slice = &bytes[*cursor..*cursor + count];
    *cursor += count;
    Ok(slice)
}
