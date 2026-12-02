//! Kodeki snapshotów świata (`WeatherSnapshot`, `WorldSnapshot`), walidacja skończonych wartości oraz migracja `playerdata` v4->v5.

use super::entries::*;
use super::types::*;
use super::wire::{PacketReader, PacketWriter, WireCodec};

pub(super) fn write_vec_u16<T: WireCodec>(pw: &mut PacketWriter, slice: &[T], max_len: usize) {
    let count = slice.len().min(max_len);
    pw.write_u16(count as u16);
    for item in slice.iter().take(count) {
        item.encode(pw);
    }
}

pub(super) fn read_vec_u16_checked<T: WireCodec>(
    pr: &mut PacketReader<'_>,
    max_len: usize,
    err: &'static str,
) -> Result<Vec<T>, &'static str> {
    let count = pr.read_u16()? as usize;
    if count > max_len {
        return Err(err);
    }
    let mut vec = Vec::with_capacity(count);
    for _ in 0..count {
        vec.push(T::decode(pr)?);
    }
    Ok(vec)
}

pub(super) fn all_finite(vals: &[f32]) -> bool {
    vals.iter().all(|v| v.is_finite())
}

pub(super) fn item_is_finite(i: &WorldItemEntry) -> bool {
    all_finite(&[i.x, i.y, i.z, i.velocity_x, i.velocity_y, i.velocity_z, i.pickup_delay, i.age])
}

pub(super) fn tnt_is_finite(t: &PrimedTntEntry) -> bool {
    all_finite(&[t.x, t.y, t.z, t.velocity_x, t.velocity_y, t.velocity_z, t.fuse])
}

pub(super) fn arrow_is_finite(a: &ArrowEntry) -> bool {
    all_finite(&[a.x, a.y, a.z, a.velocity_x, a.velocity_y, a.velocity_z, a.lifetime, a.damage])
}

pub(super) fn weather_is_finite(w: &WeatherSnapshot) -> bool {
    all_finite(&[w.timer, w.rain_strength, w.thunder_strength, w.lightning_timer, w.lightning_flash])
        && w.active_lightning
            .iter()
            .all(|b| all_finite(&[b.x, b.y, b.z, b.timer, b.max_duration]))
}

impl WireCodec for WeatherSnapshot {
    fn encode(&self, pw: &mut PacketWriter) {
        self.current_type.encode(pw);
        self.timer.encode(pw);
        self.rain_strength.encode(pw);
        self.thunder_strength.encode(pw);
        self.lightning_timer.encode(pw);
        self.lightning_flash.encode(pw);
        self.rng_state.encode(pw);
        let lightning = self.active_lightning.len().min(64);
        pw.write_u8(lightning as u8);
        for bolt in self.active_lightning.iter().take(lightning) {
            bolt.encode(pw);
        }
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let current_type = pr.read_u8()?;
        if current_type > 2 {
            return Err("World snapshot contains unknown weather type");
        }
        let timer = pr.read_f32()?;
        let rain_strength = pr.read_f32()?;
        let thunder_strength = pr.read_f32()?;
        let lightning_timer = pr.read_f32()?;
        let lightning_flash = pr.read_f32()?;
        let rng_state = pr.read_u64()?;
        let lightning_count = pr.read_u8()? as usize;
        if lightning_count > 64 {
            return Err("World snapshot exceeds maximum lightning count");
        }
        let mut active_lightning = Vec::with_capacity(lightning_count);
        for _ in 0..lightning_count {
            active_lightning.push(LightningEntry::decode(pr)?);
        }
        let weather = Self {
            current_type,
            timer,
            rain_strength,
            thunder_strength,
            lightning_timer,
            lightning_flash,
            rng_state,
            active_lightning,
        };
        if !weather_is_finite(&weather) {
            return Err("World snapshot contains non-finite values");
        }
        Ok(weather)
    }
}

impl WireCodec for WorldSnapshot {
    fn encode(&self, pw: &mut PacketWriter) {
        write_vec_u16(pw, &self.items, MAX_SYNCED_WORLD_ITEMS);
        write_vec_u16(pw, &self.chests, MAX_SYNCED_TILE_ENTITIES);
        write_vec_u16(pw, &self.furnaces, MAX_SYNCED_TILE_ENTITIES);
        write_vec_u16(pw, &self.primed_tnts, MAX_SYNCED_PROJECTILES);
        write_vec_u16(pw, &self.arrows, MAX_SYNCED_PROJECTILES);
        self.weather.encode(pw);
    }
    fn decode(pr: &mut PacketReader<'_>) -> Result<Self, &'static str> {
        let snapshot = Self {
            items: read_vec_u16_checked(pr, MAX_SYNCED_WORLD_ITEMS, "World snapshot exceeds maximum item count")?,
            chests: read_vec_u16_checked(pr, MAX_SYNCED_TILE_ENTITIES, "World snapshot exceeds maximum chest count")?,
            furnaces: read_vec_u16_checked(pr, MAX_SYNCED_TILE_ENTITIES, "World snapshot exceeds maximum furnace count")?,
            primed_tnts: read_vec_u16_checked(pr, MAX_SYNCED_PROJECTILES, "World snapshot exceeds maximum primed TNT count")?,
            arrows: read_vec_u16_checked(pr, MAX_SYNCED_PROJECTILES, "World snapshot exceeds maximum arrow count")?,
            weather: WeatherSnapshot::decode(pr)?,
        };
        if !world_snapshot_is_finite(&snapshot) {
            return Err("World snapshot contains non-finite values");
        }
        Ok(snapshot)
    }
}

fn world_snapshot_is_finite(snapshot: &WorldSnapshot) -> bool {
    weather_is_finite(&snapshot.weather)
        && snapshot.items.iter().all(item_is_finite)
        && snapshot.furnaces.iter().all(|f| all_finite(&[f.burn_time_remaining, f.burn_time_total, f.cook_progress]))
        && snapshot.primed_tnts.iter().all(tnt_is_finite)
        && snapshot.arrows.iter().all(arrow_is_finite)
}

pub fn decode_legacy_v4_player_data(payload: &[u8]) -> Result<PlayerData, &'static str> {
    let mut pr = PacketReader::new(payload);
    if pr.read_u8()? != 0x0A {
        return Err("Unexpected packet ID in legacy player data");
    }
    let data = PlayerData {
        x: WireCodec::decode(&mut pr)?,
        y: WireCodec::decode(&mut pr)?,
        z: WireCodec::decode(&mut pr)?,
        health: WireCodec::decode(&mut pr)?,
        max_health: WireCodec::decode(&mut pr)?,
        hunger: WireCodec::decode(&mut pr)?,
        max_hunger: WireCodec::decode(&mut pr)?,
        saturation: WireCodec::decode(&mut pr)?,
        exhaustion: WireCodec::decode(&mut pr)?,
        air: WireCodec::decode(&mut pr)?,
        selected_hotbar_slot: WireCodec::decode(&mut pr)?,
        hotbar: WireCodec::decode(&mut pr)?,
        main: WireCodec::decode(&mut pr)?,
        armor: WireCodec::decode(&mut pr)?,
        offhand: WireCodec::decode(&mut pr)?,
        spawn_point: WireCodec::decode(&mut pr)?,
        dimension: 0,
        gamemode: 0,
    };
    if pr.remaining() != 0 {
        return Err("Trailing bytes in legacy v4 player data");
    }
    Ok(data)
}
