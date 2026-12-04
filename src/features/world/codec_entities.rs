//! Binary codec for persisted world entities (`ENT1`: mobs, villager trades, dropped items, arrows)
//! and extended player state (`PLX1`: cursor item, bed spawn point, burning/status effects).
//! Shared by both Singleplayer (`RUSTCRAFT11`) and dedicated server (`entities.dat`) persistence.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::player::trading::TradeOffer;
use crate::features::player::{ItemStack, SavedPlayerData};

use super::codec::read_bytes;
use super::dimension::DimensionId;

pub const PLAYER_EXT_MAGIC: &[u8; 4] = b"PLX1";
pub const ENTITIES_MAGIC: &[u8; 4] = b"ENT1";

const MAX_SAVED_MOBS: usize = 4096;
const MAX_SAVED_TRADES_PER_MOB: usize = 32;
const MAX_SAVED_ITEMS: usize = 4096;
const MAX_SAVED_ARROWS: usize = 2048;

#[derive(Clone, Debug, PartialEq)]
pub struct SavedMob {
    pub dimension: DimensionId,
    pub id: u32,
    pub kind: u8,
    pub pos: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub health: f32,
    pub is_baby: bool,
    pub age: f32,
    pub wool_color: u8,
    pub is_sheared: bool,
    pub fish_variant: u8,
    pub villager_profession: u8,
    pub home_pos: Option<Vec3>,
    pub in_love: f32,
    pub breed_cooldown: f32,
    pub trades: Vec<TradeOffer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedItemEntity {
    pub dimension: DimensionId,
    pub pos: Vec3,
    pub vel: Vec3,
    pub block: BlockId,
    pub count: u8,
    pub pickup_delay: f32,
    pub age: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedArrow {
    pub dimension: DimensionId,
    pub pos: Vec3,
    pub vel: Vec3,
    pub shooter_is_player: bool,
    pub in_ground: bool,
    pub stuck_block: Option<IVec3>,
    pub lifetime: f32,
    pub damage: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedWorldEntities {
    pub mobs: Vec<SavedMob>,
    pub items: Vec<SavedItemEntity>,
    pub arrows: Vec<SavedArrow>,
}

fn push_item(buf: &mut Vec<u8>, item: &Option<ItemStack>) {
    if let Some(s) = item {
        buf.extend_from_slice(&[s.block.to_u8(), s.count]);
        buf.extend_from_slice(&s.durability.to_le_bytes());
    } else {
        buf.extend_from_slice(&[0, 0, 0, 0]);
    }
}

fn read_item(bytes: &[u8], cursor: &mut usize) -> Result<Option<ItemStack>, String> {
    let ib = read_bytes(bytes, cursor, 4)?;
    Ok((ib[0] > 0 && ib[1] > 0).then(|| {
        let dur = u16::from_le_bytes([ib[2], ib[3]]);
        ItemStack::with_durability(BlockId::from_u8(ib[0]), ib[1], dur)
    }))
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(read_bytes(bytes, cursor, 4)?.try_into().unwrap()))
}

fn read_i32(bytes: &[u8], cursor: &mut usize) -> Result<i32, String> {
    Ok(i32::from_le_bytes(read_bytes(bytes, cursor, 4)?.try_into().unwrap()))
}

fn read_f32(bytes: &[u8], cursor: &mut usize) -> Result<f32, String> {
    let v = f32::from_le_bytes(read_bytes(bytes, cursor, 4)?.try_into().unwrap());
    if !v.is_finite() {
        return Err("non-finite float in saved world extension".to_owned());
    }
    Ok(v)
}

fn push_vec3(buf: &mut Vec<u8>, v: Vec3) {
    for f in [v.x, v.y, v.z] {
        buf.extend_from_slice(&f.to_le_bytes());
    }
}

fn read_vec3(bytes: &[u8], cursor: &mut usize) -> Result<Vec3, String> {
    Ok(Vec3::new(
        read_f32(bytes, cursor)?,
        read_f32(bytes, cursor)?,
        read_f32(bytes, cursor)?,
    ))
}

pub(crate) fn encode_player_ext(buf: &mut Vec<u8>, player: &Option<SavedPlayerData>) {
    buf.extend_from_slice(PLAYER_EXT_MAGIC);
    let Some(p) = player else {
        buf.push(0);
        return;
    };
    buf.push(1);
    push_item(buf, &p.held_item);
    if let Some(sp) = p.spawn_point {
        buf.push(1);
        buf.extend_from_slice(&sp.x.to_le_bytes());
        buf.extend_from_slice(&sp.y.to_le_bytes());
        buf.extend_from_slice(&sp.z.to_le_bytes());
    } else {
        buf.push(0);
    }
    buf.extend_from_slice(&p.fire_timer.max(0.0).to_le_bytes());
    if let Some(amp) = p.jump_boost_amplifier {
        buf.push(1);
        buf.push(amp);
        buf.extend_from_slice(&p.jump_boost_timer.max(0.0).to_le_bytes());
    } else {
        buf.push(0);
    }
}

pub(crate) fn decode_player_ext(
    bytes: &[u8],
    cursor: &mut usize,
    saved_player: &mut Option<SavedPlayerData>,
) -> Result<(), String> {
    if read_bytes(bytes, cursor, PLAYER_EXT_MAGIC.len())? != PLAYER_EXT_MAGIC {
        return Err("invalid player extension magic".to_owned());
    }
    let has_ext = read_bytes(bytes, cursor, 1)?[0];
    if has_ext == 0 {
        return Ok(());
    }
    let held_item = read_item(bytes, cursor)?;
    let has_spawn = read_bytes(bytes, cursor, 1)?[0];
    let spawn_point = if has_spawn != 0 {
        Some(IVec3::new(
            read_i32(bytes, cursor)?,
            read_i32(bytes, cursor)?,
            read_i32(bytes, cursor)?,
        ))
    } else {
        None
    };
    let fire_timer = read_f32(bytes, cursor)?.max(0.0);
    let has_jump = read_bytes(bytes, cursor, 1)?[0];
    let (jump_boost_amplifier, jump_boost_timer) = if has_jump != 0 {
        let amp = read_bytes(bytes, cursor, 1)?[0];
        let timer = read_f32(bytes, cursor)?.max(0.0);
        (Some(amp), timer)
    } else {
        (None, 0.0)
    };
    if let Some(ref mut p) = saved_player {
        p.held_item = held_item;
        p.spawn_point = spawn_point;
        p.fire_timer = fire_timer;
        p.jump_boost_amplifier = jump_boost_amplifier;
        p.jump_boost_timer = jump_boost_timer;
    }
    Ok(())
}

pub fn encode_world_entities(buf: &mut Vec<u8>, entities: &SavedWorldEntities) {
    buf.extend_from_slice(ENTITIES_MAGIC);

    let mob_count = entities.mobs.len().min(MAX_SAVED_MOBS);
    buf.extend_from_slice(&(mob_count as u32).to_le_bytes());
    for mob in &entities.mobs[..mob_count] {
        buf.push(mob.dimension.to_u8());
        buf.extend_from_slice(&mob.id.to_le_bytes());
        buf.push(mob.kind);
        push_vec3(buf, mob.pos);
        push_vec3(buf, mob.velocity);
        buf.extend_from_slice(&mob.yaw.to_le_bytes());
        buf.extend_from_slice(&mob.health.to_le_bytes());
        let mut flags = 0u8;
        if mob.is_baby {
            flags |= 1;
        }
        if mob.is_sheared {
            flags |= 2;
        }
        if mob.home_pos.is_some() {
            flags |= 4;
        }
        buf.push(flags);
        buf.extend_from_slice(&mob.age.to_le_bytes());
        buf.push(mob.wool_color);
        buf.push(mob.fish_variant);
        buf.push(mob.villager_profession);
        if let Some(hp) = mob.home_pos {
            push_vec3(buf, hp);
        }
        buf.extend_from_slice(&mob.in_love.to_le_bytes());
        buf.extend_from_slice(&mob.breed_cooldown.to_le_bytes());

        let trade_count = mob.trades.len().min(MAX_SAVED_TRADES_PER_MOB);
        buf.push(trade_count as u8);
        for tr in &mob.trades[..trade_count] {
            push_item(buf, &Some(tr.cost_a));
            push_item(buf, &tr.cost_b);
            push_item(buf, &Some(tr.result));
            buf.extend_from_slice(&tr.uses.to_le_bytes());
            buf.extend_from_slice(&tr.max_uses.to_le_bytes());
        }
    }

    let item_count = entities.items.len().min(MAX_SAVED_ITEMS);
    buf.extend_from_slice(&(item_count as u32).to_le_bytes());
    for item in &entities.items[..item_count] {
        buf.push(item.dimension.to_u8());
        push_vec3(buf, item.pos);
        push_vec3(buf, item.vel);
        buf.push(item.block.to_u8());
        buf.push(item.count.max(1));
        buf.extend_from_slice(&item.pickup_delay.to_le_bytes());
        buf.extend_from_slice(&item.age.to_le_bytes());
    }

    let arrow_count = entities.arrows.len().min(MAX_SAVED_ARROWS);
    buf.extend_from_slice(&(arrow_count as u32).to_le_bytes());
    for arrow in &entities.arrows[..arrow_count] {
        buf.push(arrow.dimension.to_u8());
        push_vec3(buf, arrow.pos);
        push_vec3(buf, arrow.vel);
        let mut flags = 0u8;
        if arrow.shooter_is_player {
            flags |= 1;
        }
        if arrow.in_ground {
            flags |= 2;
        }
        if arrow.stuck_block.is_some() {
            flags |= 4;
        }
        buf.push(flags);
        if let Some(sb) = arrow.stuck_block {
            buf.extend_from_slice(&sb.x.to_le_bytes());
            buf.extend_from_slice(&sb.y.to_le_bytes());
            buf.extend_from_slice(&sb.z.to_le_bytes());
        }
        buf.extend_from_slice(&arrow.lifetime.to_le_bytes());
        buf.extend_from_slice(&arrow.damage.to_le_bytes());
    }
}

pub fn decode_world_entities(
    bytes: &[u8],
    cursor: &mut usize,
) -> Result<SavedWorldEntities, String> {
    if read_bytes(bytes, cursor, ENTITIES_MAGIC.len())? != ENTITIES_MAGIC {
        return Err("invalid world entities extension magic".to_owned());
    }

    let mob_count = read_u32(bytes, cursor)? as usize;
    if mob_count > MAX_SAVED_MOBS {
        return Err("saved mob count exceeds limit".to_owned());
    }
    let mut mobs = Vec::with_capacity(mob_count);
    for _ in 0..mob_count {
        let dimension = DimensionId::from_u8(read_bytes(bytes, cursor, 1)?[0]);
        let id = read_u32(bytes, cursor)?;
        let kind = read_bytes(bytes, cursor, 1)?[0];
        let pos = read_vec3(bytes, cursor)?;
        let velocity = read_vec3(bytes, cursor)?;
        let yaw = read_f32(bytes, cursor)?;
        let health = read_f32(bytes, cursor)?;
        let flags = read_bytes(bytes, cursor, 1)?[0];
        let is_baby = (flags & 1) != 0;
        let is_sheared = (flags & 2) != 0;
        let has_home = (flags & 4) != 0;
        let age = read_f32(bytes, cursor)?;
        let wool_color = read_bytes(bytes, cursor, 1)?[0];
        let fish_variant = read_bytes(bytes, cursor, 1)?[0];
        let villager_profession = read_bytes(bytes, cursor, 1)?[0];
        let home_pos = if has_home {
            Some(read_vec3(bytes, cursor)?)
        } else {
            None
        };
        let in_love = read_f32(bytes, cursor)?;
        let breed_cooldown = read_f32(bytes, cursor)?;
        let trade_count = (read_bytes(bytes, cursor, 1)?[0] as usize).min(MAX_SAVED_TRADES_PER_MOB);
        let mut trades = Vec::with_capacity(trade_count);
        for _ in 0..trade_count {
            let cost_a = read_item(bytes, cursor)?
                .unwrap_or_else(|| ItemStack::new(BlockId::Emerald, 1));
            let cost_b = read_item(bytes, cursor)?;
            let result = read_item(bytes, cursor)?
                .unwrap_or_else(|| ItemStack::new(BlockId::Bread, 1));
            let uses = read_u32(bytes, cursor)?;
            let max_uses = read_u32(bytes, cursor)?.max(1);
            trades.push(TradeOffer {
                cost_a,
                cost_b,
                result,
                uses,
                max_uses,
            });
        }
        mobs.push(SavedMob {
            dimension,
            id,
            kind,
            pos,
            velocity,
            yaw,
            health,
            is_baby,
            age,
            wool_color,
            is_sheared,
            fish_variant,
            villager_profession,
            home_pos,
            in_love,
            breed_cooldown,
            trades,
        });
    }

    let item_count = read_u32(bytes, cursor)? as usize;
    if item_count > MAX_SAVED_ITEMS {
        return Err("saved item entity count exceeds limit".to_owned());
    }
    let mut items = Vec::with_capacity(item_count);
    for _ in 0..item_count {
        let dimension = DimensionId::from_u8(read_bytes(bytes, cursor, 1)?[0]);
        let pos = read_vec3(bytes, cursor)?;
        let vel = read_vec3(bytes, cursor)?;
        let block = BlockId::from_u8(read_bytes(bytes, cursor, 1)?[0]);
        let count = read_bytes(bytes, cursor, 1)?[0].max(1);
        let pickup_delay = read_f32(bytes, cursor)?;
        let age = read_f32(bytes, cursor)?;
        if block != BlockId::Air {
            items.push(SavedItemEntity {
                dimension,
                pos,
                vel,
                block,
                count,
                pickup_delay,
                age,
            });
        }
    }

    let arrow_count = read_u32(bytes, cursor)? as usize;
    if arrow_count > MAX_SAVED_ARROWS {
        return Err("saved arrow count exceeds limit".to_owned());
    }
    let mut arrows = Vec::with_capacity(arrow_count);
    for _ in 0..arrow_count {
        let dimension = DimensionId::from_u8(read_bytes(bytes, cursor, 1)?[0]);
        let pos = read_vec3(bytes, cursor)?;
        let vel = read_vec3(bytes, cursor)?;
        let flags = read_bytes(bytes, cursor, 1)?[0];
        let shooter_is_player = (flags & 1) != 0;
        let in_ground = (flags & 2) != 0;
        let has_stuck = (flags & 4) != 0;
        let stuck_block = if has_stuck {
            Some(IVec3::new(
                read_i32(bytes, cursor)?,
                read_i32(bytes, cursor)?,
                read_i32(bytes, cursor)?,
            ))
        } else {
            None
        };
        let lifetime = read_f32(bytes, cursor)?;
        let damage = read_f32(bytes, cursor)?;
        arrows.push(SavedArrow {
            dimension,
            pos,
            vel,
            shooter_is_player,
            in_ground,
            stuck_block,
            lifetime,
            damage,
        });
    }

    Ok(SavedWorldEntities {
        mobs,
        items,
        arrows,
    })
}
