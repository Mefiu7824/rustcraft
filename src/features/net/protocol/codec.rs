//! Kodeki strukturalne pakietów v5, kolekcje wektorowe oraz ekstrakcja ramek ze strumienia TCP.

use super::entries::*;
use super::snapshot_codec::{
    arrow_is_finite, item_is_finite, read_vec_u16_checked, tnt_is_finite, write_vec_u16,
};
use super::types::*;
use super::wire::{PacketReader, PacketWriter, WireCodec};

macro_rules! impl_struct_codec {
    ($($ty:ident { $($field:ident),+ $(,)? }),* $(,)?) => {
        $(
            impl WireCodec for $ty {
                fn encode(&self, pw: &mut PacketWriter) {
                    $(self.$field.encode(pw);)+
                }
                fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
                    Ok(Self {
                        $($field: WireCodec::decode(pr)?,)+
                    })
                }
            }
        )*
    };
}

impl_struct_codec! {
    PlayerInfo { id, nickname, ping_ms },
    PlayerPosUpdate { id, x, y, z, yaw, pitch, is_sneaking, is_sprinting, dimension, is_dead },
    MobSyncEntry { id, kind, x, y, z, yaw, health, is_dead, walk_phase, is_baby, wool_color, is_sheared, is_puffed, fuse, is_ignited, dimension },
    PlayerItemStack { block, count, durability },
    InventorySnapshot { selected_hotbar_slot, hotbar, main, armor, offhand, cursor },
    PlayerData { x, y, z, health, max_health, hunger, max_hunger, saturation, exhaustion, air, selected_hotbar_slot, hotbar, main, armor, offhand, spawn_point, dimension, gamemode },
    WorldItemEntry { id, dimension, x, y, z, velocity_x, velocity_y, velocity_z, block, count, pickup_delay, age },
    ChestSnapshot { x, y, z, items },
    FurnaceSnapshot { x, y, z, input, fuel, output, burn_time_remaining, burn_time_total, cook_progress },
    PrimedTntEntry { dimension, x, y, z, velocity_x, velocity_y, velocity_z, fuse },
    ArrowEntry { id, dimension, x, y, z, velocity_x, velocity_y, velocity_z, shooter_is_player, in_ground, lifetime, damage },
    LightningEntry { x, y, z, timer, max_duration, seed },
    PortalFrameEntry { dimension, origin_x, origin_y, origin_z, width, height, axis },
    PortalLinkEntry { id, overworld, rether },
}

fn read_vec_u16_capped<T: WireCodec>(
    pr: &mut PacketReader<'_>,
    cap_hint: usize,
) -> Result<Vec<T>, &'static str> {
    let count = pr.read_u16()? as usize;
    let mut vec = Vec::with_capacity(count.min(cap_hint));
    for _ in 0..count {
        vec.push(T::decode(pr)?);
    }
    Ok(vec)
}

impl WireCodec for Vec<u8> {
    fn encode(&self, pw: &mut PacketWriter) {
        let len = self.len().min(MAX_COMPRESSED_CHUNK_BYTES);
        pw.write_u32(len as u32);
        pw.buf.extend_from_slice(&self[..len]);
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let len = pr.read_u32()? as usize;
        if len > MAX_COMPRESSED_CHUNK_BYTES {
            return Err("Compressed chunk payload exceeds maximum size");
        }
        if pr.remaining() < len {
            return Err("Unexpected EOF reading compressed chunk payload");
        }
        let slice = &pr.data[pr.cursor..pr.cursor + len];
        pr.cursor += len;
        Ok(slice.to_vec())
    }
}

impl WireCodec for SkinPayload {
    fn encode(&self, pw: &mut PacketWriter) {
        let len = self.0.len().min(crate::features::player::MAX_SKIN_WIRE_BYTES);
        pw.write_u32(len as u32);
        pw.buf.extend_from_slice(&self.0[..len]);
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let len = pr.read_u32()? as usize;
        if len > crate::features::player::MAX_SKIN_WIRE_BYTES {
            return Err("Skin payload exceeds maximum 64 KiB size");
        }
        if pr.remaining() < len {
            return Err("Unexpected EOF reading skin payload");
        }
        let slice = &pr.data[pr.cursor..pr.cursor + len];
        pr.cursor += len;
        Ok(Self(slice.to_vec()))
    }
}

impl WireCodec for crate::features::player::DeathCause {
    fn encode(&self, pw: &mut PacketWriter) {
        pw.write_u8(*self as u8);
    }

    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        Ok(Self::from_u8(pr.read_u8()?))
    }
}

impl WireCodec for Vec<MobSyncEntry> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, MAX_SYNCED_MOBS); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        read_vec_u16_checked(pr, MAX_SYNCED_MOBS, "Mob snapshot exceeds maximum entity count")
    }
}

impl WireCodec for Vec<PlayerInfo> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, u16::MAX as usize); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> { read_vec_u16_capped(pr, 1024) }
}

impl WireCodec for Vec<PlayerPosUpdate> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, u16::MAX as usize); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> { read_vec_u16_capped(pr, 1024) }
}

impl WireCodec for Vec<PortalLinkEntry> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, MAX_SYNCED_PORTALS); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        read_vec_u16_checked(pr, MAX_SYNCED_PORTALS, "Portal sync exceeds maximum portal count")
    }
}

impl WireCodec for Vec<WorldItemEntry> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, MAX_SYNCED_WORLD_ITEMS); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let vec = read_vec_u16_checked(pr, MAX_SYNCED_WORLD_ITEMS, "Item sync exceeds maximum item count")?;
        if !vec.iter().all(item_is_finite) {
            return Err("Item sync contains non-finite values");
        }
        Ok(vec)
    }
}

impl WireCodec for Vec<ArrowEntry> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, MAX_SYNCED_PROJECTILES); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let vec = read_vec_u16_checked(pr, MAX_SYNCED_PROJECTILES, "Arrow sync exceeds maximum arrow count")?;
        if !vec.iter().all(arrow_is_finite) {
            return Err("Arrow sync contains non-finite values");
        }
        Ok(vec)
    }
}

impl WireCodec for Vec<PrimedTntEntry> {
    fn encode(&self, pw: &mut PacketWriter) { write_vec_u16(pw, self, MAX_SYNCED_PROJECTILES); }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let vec = read_vec_u16_checked(pr, MAX_SYNCED_PROJECTILES, "TNT sync exceeds maximum TNT count")?;
        if !vec.iter().all(tnt_is_finite) {
            return Err("TNT sync contains non-finite values");
        }
        Ok(vec)
    }
}

impl WireCodec for Vec<(i32, i32, i32, u8)> {
    fn encode(&self, pw: &mut PacketWriter) {
        pw.write_u32(self.len().min(u32::MAX as usize) as u32);
        for item in self {
            item.encode(pw);
        }
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let count = pr.read_u32()? as usize;
        let mut vec = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            vec.push(WireCodec::decode(pr)?);
        }
        Ok(vec)
    }
}

impl WireCodec for Vec<(i32, i32)> {
    fn encode(&self, pw: &mut PacketWriter) {
        write_vec_u16(pw, self, MAX_WORLDMAP_TILE_REQUEST);
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        read_vec_u16_checked(
            pr,
            MAX_WORLDMAP_TILE_REQUEST,
            "World map tile request exceeds maximum batch size",
        )
    }
}

impl WireCodec for Vec<ModSyncEntry> {
    fn encode(&self, pw: &mut PacketWriter) {
        pw.write_u16(self.len().min(u16::MAX as usize) as u16);
        for m in self {
            pw.write_string(&m.mod_id);
            let bytes = m.content.as_bytes();
            pw.write_u32(bytes.len().min(u32::MAX as usize) as u32);
            pw.buf.extend_from_slice(bytes);
        }
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let count = pr.read_u16()? as usize;
        let mut mods = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let mod_id = pr.read_string()?;
            let len = pr.read_u32()? as usize;
            if pr.remaining() < len {
                return Err("Unexpected EOF reading mod payload content");
            }
            let content = String::from_utf8_lossy(&pr.data[pr.cursor..pr.cursor + len]).into_owned();
            pr.cursor += len;
            mods.push(ModSyncEntry { mod_id, content });
        }
        Ok(mods)
    }
}

macro_rules! impl_packet_codec {
    ($enum_ty:ident, $unknown_err:literal, $( $opcode:literal => $variant:ident $( { $($field:ident),+ } )? ),* $(,)?) => {
        impl $enum_ty {
            pub fn serialize(&self) -> Vec<u8> {
                match self {
                    $(
                        Self::$variant $( { $($field),+ } )? => {
                            #[allow(unused_mut)]
                            let mut pw = PacketWriter::new($opcode);
                            $( $( $field.encode(&mut pw); )+ )?
                            pw.finish()
                        }
                    )*
                }
            }

            pub fn deserialize(data: &[u8]) -> Result<Self, &'static str> {
                let mut pr = PacketReader::new(data);
                let id = pr.read_u8()?;
                match id {
                    $(
                        $opcode => Ok(Self::$variant $( { $($field: WireCodec::decode(&mut pr)?),+ } )?),
                    )*
                    _ => Err($unknown_err),
                }
            }
        }
    };
}

impl_packet_codec! {
    ClientPacket, "Unknown client packet ID",
    0x01 => Handshake { protocol_version, nickname, platform },
    0x02 => PlayerMove { x, y, z, yaw, pitch, is_sneaking, is_sprinting, is_blocking, dimension, last_teleport_id },
    0x03 => BlockChange { x, y, z, block, dimension },
    0x04 => ChatMessage { text },
    0x05 => Ping { seq },
    0x06 => Disconnect { reason },
    0x07 => AttackPlayer { target_id, damage },
    0x09 => PlayerDeath { cause },
    0x0B => Pong { seq },
    0x0D => AttackMob { mob_id, damage },
    0x0E => SpawnMob { kind, x, y, z },
    0x0F => ViewDistance { chunks },
    0x10 => PortalIgniteRequest { dimension, x, y, z },
    0x11 => PlayerRespawn,
    0x12 => ShootArrow { dimension, x, y, z, vx, vy, vz, damage },
    0x13 => PickupArrow { arrow_id },
    0x14 => DropItem { dimension, x, y, z, vx, vy, vz, block, count },
    0x15 => PickupItem { item_id },
    0x16 => ContainerAction { base_rev, inv_rev, dimension, kind, x, y, z, inv, chest, furnace },
    0x17 => InteractBlock { dimension, x, y, z },
    0x18 => SelectHotbarSlot { slot },
    0x19 => StartMining { dimension, x, y, z },
    0x1A => CraftRecipe { grid_size, pattern, times, to_cursor },
    0x1B => InteractMob { mob_id },
    0x1C => VillagerTrade { mob_id, trade_idx },
    0x1D => FishingAction { action, dimension, x, y, z },
    0x1E => ConsumeHeldItem,
    0x1F => InventoryRearrange { base_rev, inv },
    0x20 => ClaimQuestReward { quest_idx },
    0x21 => StatusRequest,
    0x22 => WorldMapTileRequest { dimension, zoom, tiles },
    0x23 => StopMining,
    0x24 => PlayerSkin { variant, png_data },
}

impl_packet_codec! {
    ServerPacket, "Unknown server packet ID",
    0x81 => LoginSuccess { player_id, spawn_x, spawn_y, spawn_z, time_of_day, gamemode, permission_level, allow_fly, view_distance, dimension },
    0x82 => LoginDisconnect { reason },
    0x83 => PlayerList { players },
    0x84 => PlayerJoined { id, nickname },
    0x85 => PlayerLeft { id, nickname, reason },
    0x86 => PlayerPositions { updates },
    0x87 => BlockChange { x, y, z, block, meta, dimension },
    0x88 => ChatMessage { sender, text, is_system },
    0x89 => TimeSync { time_of_day },
    0x8A => Pong { seq },
    0x8B => Teleport { x, y, z, dimension, teleport_id },
    0x8C => PlayerHurt { victim_id, attacker_id, damage, knockback_x, knockback_z },
    0x8D => ModSync { mods },
    0x8F => MobSnapshot { mobs },
    0x90 => PlayerData { data },
    0x91 => Ping { seq },
    0x95 => PlayerPermissions { gamemode, permission_level, allow_fly },
    0x97 => PlayerCommandEffect { effect, amplifier, duration },
    0x98 => ChunkData { dimension, cx, cz, compressed },
    0x99 => ChunkUnload { dimension, cx, cz },
    0x9A => PortalSync { portals },
    0x9B => PortalAdded { portal },
    0x9C => PortalRemoved { portal_id },
    0x9D => PlayerState { player_id, is_dead, dimension },
    0x9E => ArrowSync { arrows },
    0x9F => ArrowHitPlayer { arrow_id, damage, knockback_x, knockback_z },
    0xA0 => ItemSync { items },
    0xA1 => WorldEvent { event_kind, dimension, x, y, z, param },
    0xA2 => ContainerSync { rev, dimension, kind, x, y, z, chest, furnace },
    0xA3 => WeatherSync { weather },
    0xA4 => TntSync { tnts },
    0xA5 => InventorySync { rev, inv },
    0xA6 => PlayerVitalsSync { health, max_health, hunger, max_hunger, saturation, exhaustion, air, max_air, death_cause, fire_timer },
    0xA7 => QuestProgressSync { data },
    0xA8 => StatusResponse { motd, player_count, max_players, protocol_version },
    0xA9 => ServerFeatures { enable_rether, enable_quests, enable_minimap, enable_worldmap, worldmap_full_visibility, worldmap_max_zoom_out, pause_should_stop_player, enable_villager_trading, spawn_protection, world_spawn_x, world_spawn_z },
    0xAA => WorldMapTileData { dimension, zoom, tx, tz, compressed_rgb },
    0xAB => AchievementProgressSync { data },
    0xAC => BlockBreakProgress { breaker_id, dimension, x, y, z, stage },
    0xAD => PlayerSkinSync { player_id, skin_data },
}

pub fn encode_player_data_record(data: &PlayerData) -> Vec<u8> {
    let mut pw = PacketWriter::new(0x0A);
    data.encode(&mut pw);
    pw.finish()
}

pub fn decode_player_data_record(raw: &[u8]) -> Result<PlayerData, &'static str> {
    let mut pr = PacketReader::new(raw);
    if pr.read_u8()? != 0x0A {
        return Err("Unexpected packet tag in player data file");
    }
    PlayerData::decode(&mut pr)
}

pub fn extract_packets(buffer: &mut Vec<u8>) -> Result<Vec<Vec<u8>>, &'static str> {
    let mut packets = Vec::new();
    loop {
        if buffer.len() < 4 {
            break;
        }
        let payload_len = u32::from_le_bytes(buffer[0..4].try_into().unwrap()) as usize;
        if payload_len == 0 || payload_len > MAX_PACKET_SIZE {
            buffer.clear();
            return Err("Invalid packet frame length");
        }
        if buffer.len() < 4 + payload_len {
            break;
        }
        let packet_data = buffer[4..4 + payload_len].to_vec();
        buffer.drain(0..4 + payload_len);
        packets.push(packet_data);
    }
    Ok(packets)
}
