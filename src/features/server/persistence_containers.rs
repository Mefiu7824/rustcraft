//! Serializacja kontenerów (`containers.dat`, format `RCCNT1`) dla serwera dedykowanego.

use std::collections::HashMap;
use std::path::Path;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::player::ItemStack;
use crate::features::world::{ChestData, DimensionId, FurnaceData};

use super::persistence::atomic_write;

const CONTAINERS_MAGIC: &[u8; 6] = b"RCCNT1";

fn push_container_item(buf: &mut Vec<u8>, stack: &Option<ItemStack>) {
    if let Some(s) = stack {
        buf.extend_from_slice(&[s.block.to_u8(), s.count]);
        buf.extend_from_slice(&s.durability.to_le_bytes());
    } else {
        buf.extend_from_slice(&[0, 0, 0, 0]);
    }
}

fn read_container_item(bytes: &[u8], off: &mut usize) -> Option<Option<ItemStack>> {
    let sl = bytes.get(*off..*off + 4)?;
    *off += 4;
    let bid = BlockId::from_u8(sl[0]);
    let cnt = sl[1];
    let dur = u16::from_le_bytes([sl[2], sl[3]]);
    Some((bid != BlockId::Air && cnt > 0).then(|| ItemStack::with_durability(bid, cnt, dur)))
}

pub(super) fn save_dir_containers(
    path: &Path,
    chests: &HashMap<(DimensionId, IVec3), ChestData>,
    furnaces: &HashMap<(DimensionId, IVec3), FurnaceData>,
) -> Result<(), String> {
    let mut b = Vec::with_capacity(14 + chests.len() * 121 + furnaces.len() * 37);
    b.extend_from_slice(CONTAINERS_MAGIC);
    b.extend_from_slice(&(chests.len() as u32).to_le_bytes());
    for (&(dim, pos), c) in chests {
        b.push(dim.to_u8());
        for v in [pos.x, pos.y, pos.z] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for it in &c.items {
            push_container_item(&mut b, it);
        }
    }
    b.extend_from_slice(&(furnaces.len() as u32).to_le_bytes());
    for (&(dim, pos), f) in furnaces {
        b.push(dim.to_u8());
        for v in [pos.x, pos.y, pos.z] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        for it in [&f.input, &f.fuel, &f.output] {
            push_container_item(&mut b, it);
        }
        for t in [f.burn_time_remaining, f.burn_time_total, f.cook_progress] {
            b.extend_from_slice(&t.to_le_bytes());
        }
    }
    atomic_write(path, &b)
}

pub(super) fn load_dir_containers(
    path: &Path,
) -> (
    HashMap<(DimensionId, IVec3), ChestData>,
    HashMap<(DimensionId, IVec3), FurnaceData>,
) {
    let (mut chests, mut furnaces) = (HashMap::new(), HashMap::new());
    let Ok(bytes) = std::fs::read(path) else {
        return (chests, furnaces);
    };
    if bytes.len() < 10 || &bytes[..6] != CONTAINERS_MAGIC {
        return (chests, furnaces);
    }
    let mut off = 6usize;
    let rd_u32 = |b: &[u8], o: &mut usize| -> Option<u32> {
        let s = b.get(*o..*o + 4)?;
        *o += 4;
        Some(u32::from_le_bytes(s.try_into().ok()?))
    };
    let rd_i32 = |b: &[u8], o: &mut usize| -> Option<i32> {
        let s = b.get(*o..*o + 4)?;
        *o += 4;
        Some(i32::from_le_bytes(s.try_into().ok()?))
    };
    let rd_f32 = |b: &[u8], o: &mut usize| -> Option<f32> {
        let s = b.get(*o..*o + 4)?;
        *o += 4;
        Some(f32::from_le_bytes(s.try_into().ok()?))
    };
    let rd_key = |b: &[u8], o: &mut usize| -> Option<(DimensionId, IVec3)> {
        let dim = DimensionId::from_u8(*b.get(*o)?);
        *o += 1;
        Some((dim, IVec3::new(rd_i32(b, o)?, rd_i32(b, o)?, rd_i32(b, o)?)))
    };
    if let Some(cnt) = rd_u32(&bytes, &mut off) {
        for _ in 0..cnt {
            let Some(key) = rd_key(&bytes, &mut off) else {
                break;
            };
            let mut chest = ChestData::new();
            let mut ok = true;
            for slot in &mut chest.items {
                if let Some(it) = read_container_item(&bytes, &mut off) {
                    *slot = it;
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
            chests.insert(key, chest);
        }
    }
    if let Some(cnt) = rd_u32(&bytes, &mut off) {
        for _ in 0..cnt {
            let Some(key) = rd_key(&bytes, &mut off) else {
                break;
            };
            let Some(i0) = read_container_item(&bytes, &mut off) else {
                break;
            };
            let Some(i1) = read_container_item(&bytes, &mut off) else {
                break;
            };
            let Some(i2) = read_container_item(&bytes, &mut off) else {
                break;
            };
            let (Some(r), Some(t), Some(c)) = (
                rd_f32(&bytes, &mut off),
                rd_f32(&bytes, &mut off),
                rd_f32(&bytes, &mut off),
            ) else {
                break;
            };
            furnaces.insert(
                key,
                FurnaceData {
                    input: i0,
                    fuel: i1,
                    output: i2,
                    burn_time_remaining: r,
                    burn_time_total: t,
                    cook_progress: c,
                },
            );
        }
    }
    (chests, furnaces)
}
