//! Lekki format binarny schematów budowli `RCSCHEM1` (kompresja zlib) z paletą nazw bloków,
//! `fluid_meta`, kontenerami (`ChestData`/`FurnaceData`), nazwami markerów oraz rotacją 0/90/180/270°.

use std::collections::HashMap;
use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::core::math::IVec3;
use crate::features::blocks::BlockId;
use crate::features::player::ItemStack;

use super::constants::CHUNK_SIZE_Y;
use super::tile_entity::{ChestData, FurnaceData};

pub const SCHEMATIC_MAGIC: &[u8; 8] = b"RCSCHEM1";
pub const MAX_SCHEMATIC_VOLUME: usize = 128 * 64 * 128;
const MAX_PALETTE_ENTRIES: usize = 4096;
const MAX_TILE_ENTITIES: usize = 4096;
const MAX_MARKERS: usize = 1024;
const MAX_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SchematicRotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl SchematicRotation {
    pub fn from_degrees(deg: i32) -> Self {
        match deg.rem_euclid(360) {
            45..=134 => Self::Deg90,
            135..=224 => Self::Deg180,
            225..=314 => Self::Deg270,
            _ => Self::Deg0,
        }
    }

    #[inline]
    pub fn transform_local(self, lx: i32, lz: i32, width: i32, depth: i32) -> (i32, i32) {
        match self {
            Self::Deg0 => (lx, lz),
            Self::Deg90 => (depth - 1 - lz, lx),
            Self::Deg180 => (width - 1 - lx, depth - 1 - lz),
            Self::Deg270 => (lz, width - 1 - lx),
        }
    }

    #[inline]
    pub fn rotated_dims(self, width: i32, depth: i32) -> (i32, i32) {
        match self {
            Self::Deg0 | Self::Deg180 => (width, depth),
            Self::Deg90 | Self::Deg270 => (depth, width),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchematicChest {
    pub x: u16,
    pub y: u16,
    pub z: u16,
    pub data: ChestData,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchematicFurnace {
    pub x: u16,
    pub y: u16,
    pub z: u16,
    pub data: FurnaceData,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchematicMarker {
    pub name: String,
    pub offset: IVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PasteResult {
    pub min: IVec3,
    pub max: IVec3,
    pub placed_blocks: usize,
    pub markers: Vec<(String, IVec3)>,
    pub chests: Vec<(IVec3, ChestData)>,
    pub furnaces: Vec<(IVec3, FurnaceData)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schematic {
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub origin_offset: IVec3,
    pub palette: Vec<String>,
    pub blocks: Vec<u16>,
    pub fluid_meta: Option<Vec<u8>>,
    pub chests: Vec<SchematicChest>,
    pub furnaces: Vec<SchematicFurnace>,
    pub markers: Vec<SchematicMarker>,
}

impl Schematic {
    #[inline]
    pub fn volume(&self) -> usize {
        self.width as usize * self.height as usize * self.depth as usize
    }

    #[inline]
    pub fn index(&self, lx: usize, ly: usize, lz: usize) -> usize {
        (lx * self.height as usize + ly) * self.depth as usize + lz
    }

    pub fn block_palette_name(block: BlockId) -> String {
        match block {
            BlockId::Custom(id) => format!("custom:{id}"),
            other => other.variant_name().to_string(),
        }
    }

    pub fn resolve_block_name(name: &str) -> BlockId {
        let trimmed = name.trim();
        if let Some(rest) = trimmed.strip_prefix("custom:") {
            if let Ok(id) = rest.parse::<u8>() {
                return BlockId::from_u8(id);
            }
        }
        if let Ok(id) = trimmed.parse::<u8>() {
            return BlockId::from_u8(id);
        }
        let norm: String = trimmed
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        for &b in &BlockId::VANILLA_ALL {
            if b.variant_name().eq_ignore_ascii_case(&norm) {
                return b;
            }
        }
        BlockId::Air
    }

    pub fn capture_from_fn<F>(
        min: IVec3,
        max: IVec3,
        mut read_block_meta: F,
        chests: Vec<(IVec3, ChestData)>,
        furnaces: Vec<(IVec3, FurnaceData)>,
        markers: Vec<(String, IVec3)>,
    ) -> Result<Self, String>
    where
        F: FnMut(IVec3) -> (BlockId, u8),
    {
        let lo = IVec3::new(
            min.x.min(max.x),
            min.y.min(max.y).clamp(0, CHUNK_SIZE_Y - 1),
            min.z.min(max.z),
        );
        let hi = IVec3::new(
            min.x.max(max.x),
            min.y.max(max.y).clamp(0, CHUNK_SIZE_Y - 1),
            min.z.max(max.z),
        );
        let width = (hi.x - lo.x + 1) as usize;
        let height = (hi.y - lo.y + 1) as usize;
        let depth = (hi.z - lo.z + 1) as usize;
        let vol = width
            .checked_mul(height)
            .and_then(|v| v.checked_mul(depth))
            .ok_or_else(|| "Schematic dimensions overflow".to_string())?;
        if vol == 0 || vol > MAX_SCHEMATIC_VOLUME {
            return Err(format!(
                "Schematic volume {vol} out of bounds (1..={MAX_SCHEMATIC_VOLUME})"
            ));
        }

        let mut palette = Vec::new();
        let mut palette_idx: HashMap<u8, u16> = HashMap::new();
        let mut blocks = Vec::with_capacity(vol);
        let mut metas = vec![0u8; vol];
        let mut any_meta = false;

        for lx in 0..width {
            for ly in 0..height {
                for lz in 0..depth {
                    let wp = IVec3::new(lo.x + lx as i32, lo.y + ly as i32, lo.z + lz as i32);
                    let (blk, meta) = read_block_meta(wp);
                    let idx = *palette_idx.entry(blk.to_u8()).or_insert_with(|| {
                        let i = palette.len() as u16;
                        palette.push(Self::block_palette_name(blk));
                        i
                    });
                    let flat = (lx * height + ly) * depth + lz;
                    blocks.push(idx);
                    if meta != 0 {
                        metas[flat] = meta;
                        any_meta = true;
                    }
                }
            }
        }

        let rel_chests = chests
            .into_iter()
            .filter_map(|(pos, data)| {
                let (rx, ry, rz) = (pos.x - lo.x, pos.y - lo.y, pos.z - lo.z);
                if (0..width as i32).contains(&rx)
                    && (0..height as i32).contains(&ry)
                    && (0..depth as i32).contains(&rz)
                {
                    Some(SchematicChest {
                        x: rx as u16,
                        y: ry as u16,
                        z: rz as u16,
                        data,
                    })
                } else {
                    None
                }
            })
            .take(MAX_TILE_ENTITIES)
            .collect();

        let rel_furnaces = furnaces
            .into_iter()
            .filter_map(|(pos, data)| {
                let (rx, ry, rz) = (pos.x - lo.x, pos.y - lo.y, pos.z - lo.z);
                if (0..width as i32).contains(&rx)
                    && (0..height as i32).contains(&ry)
                    && (0..depth as i32).contains(&rz)
                {
                    Some(SchematicFurnace {
                        x: rx as u16,
                        y: ry as u16,
                        z: rz as u16,
                        data,
                    })
                } else {
                    None
                }
            })
            .take(MAX_TILE_ENTITIES)
            .collect();

        let rel_markers = markers
            .into_iter()
            .take(MAX_MARKERS)
            .map(|(name, pos)| SchematicMarker {
                name,
                offset: IVec3::new(pos.x - lo.x, pos.y - lo.y, pos.z - lo.z),
            })
            .collect();

        Ok(Self {
            width: width as u16,
            height: height as u16,
            depth: depth as u16,
            origin_offset: IVec3::new(0, 0, 0),
            palette,
            blocks,
            fluid_meta: any_meta.then_some(metas),
            chests: rel_chests,
            furnaces: rel_furnaces,
            markers: rel_markers,
        })
    }

    pub fn paste_into_fn<F>(
        &self,
        origin: IVec3,
        rotation: SchematicRotation,
        ignore_air: bool,
        mut write_block_meta: F,
    ) -> PasteResult
    where
        F: FnMut(IVec3, BlockId, u8),
    {
        let resolved: Vec<BlockId> = self
            .palette
            .iter()
            .map(|name| Self::resolve_block_name(name))
            .collect();
        let w = self.width as i32;
        let h = self.height as i32;
        let d = self.depth as i32;
        let base = IVec3::new(
            origin.x + self.origin_offset.x,
            origin.y + self.origin_offset.y,
            origin.z + self.origin_offset.z,
        );
        let mut placed = 0usize;

        for lx in 0..w {
            for ly in 0..h {
                let wy = base.y + ly;
                if !(0..CHUNK_SIZE_Y).contains(&wy) {
                    continue;
                }
                for lz in 0..d {
                    let flat = self.index(lx as usize, ly as usize, lz as usize);
                    let pal_idx = self.blocks.get(flat).copied().unwrap_or(0) as usize;
                    let blk = resolved.get(pal_idx).copied().unwrap_or(BlockId::Air);
                    if ignore_air && blk == BlockId::Air {
                        continue;
                    }
                    let meta = self
                        .fluid_meta
                        .as_ref()
                        .and_then(|m| m.get(flat).copied())
                        .unwrap_or(0);
                    let (rx, rz) = rotation.transform_local(lx, lz, w, d);
                    let wp = IVec3::new(base.x + rx, wy, base.z + rz);
                    write_block_meta(wp, blk, meta);
                    placed += 1;
                }
            }
        }

        let (rw, rd) = rotation.rotated_dims(w, d);
        let min = IVec3::new(base.x, base.y.clamp(0, CHUNK_SIZE_Y - 1), base.z);
        let max = IVec3::new(
            base.x + (rw - 1).max(0),
            (base.y + h - 1).clamp(0, CHUNK_SIZE_Y - 1),
            base.z + (rd - 1).max(0),
        );

        let markers = self
            .markers
            .iter()
            .map(|m| {
                let (rx, rz) = rotation.transform_local(m.offset.x, m.offset.z, w, d);
                (
                    m.name.clone(),
                    IVec3::new(base.x + rx, base.y + m.offset.y, base.z + rz),
                )
            })
            .collect();

        let chests = self
            .chests
            .iter()
            .filter_map(|c| {
                let wy = base.y + c.y as i32;
                if !(0..CHUNK_SIZE_Y).contains(&wy) {
                    return None;
                }
                let (rx, rz) = rotation.transform_local(c.x as i32, c.z as i32, w, d);
                Some((IVec3::new(base.x + rx, wy, base.z + rz), c.data.clone()))
            })
            .collect();

        let furnaces = self
            .furnaces
            .iter()
            .filter_map(|f| {
                let wy = base.y + f.y as i32;
                if !(0..CHUNK_SIZE_Y).contains(&wy) {
                    return None;
                }
                let (rx, rz) = rotation.transform_local(f.x as i32, f.z as i32, w, d);
                Some((IVec3::new(base.x + rx, wy, base.z + rz), f.data.clone()))
            })
            .collect();

        PasteResult {
            min,
            max,
            placed_blocks: placed,
            markers,
            chests,
            furnaces,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let vol = self.volume();
        if vol == 0 || vol > MAX_SCHEMATIC_VOLUME || self.blocks.len() != vol {
            return Err("Invalid schematic block payload length".to_string());
        }
        let mut raw = Vec::with_capacity(64 + vol * 2);
        raw.extend_from_slice(&self.width.to_le_bytes());
        raw.extend_from_slice(&self.height.to_le_bytes());
        raw.extend_from_slice(&self.depth.to_le_bytes());
        raw.extend_from_slice(&(self.origin_offset.x as i16).to_le_bytes());
        raw.extend_from_slice(&(self.origin_offset.y as i16).to_le_bytes());
        raw.extend_from_slice(&(self.origin_offset.z as i16).to_le_bytes());

        let pal_len = self.palette.len().min(MAX_PALETTE_ENTRIES) as u16;
        raw.extend_from_slice(&pal_len.to_le_bytes());
        for name in self.palette.iter().take(pal_len as usize) {
            write_str(&mut raw, name);
        }

        for &idx in &self.blocks {
            raw.extend_from_slice(&idx.to_le_bytes());
        }

        if let Some(meta) = &self.fluid_meta {
            if meta.len() == vol {
                raw.push(1);
                raw.extend_from_slice(meta);
            } else {
                raw.push(0);
            }
        } else {
            raw.push(0);
        }

        let chest_len = self.chests.len().min(MAX_TILE_ENTITIES) as u16;
        raw.extend_from_slice(&chest_len.to_le_bytes());
        for c in self.chests.iter().take(chest_len as usize) {
            raw.extend_from_slice(&c.x.to_le_bytes());
            raw.extend_from_slice(&c.y.to_le_bytes());
            raw.extend_from_slice(&c.z.to_le_bytes());
            for slot in &c.data.items {
                write_opt_stack(&mut raw, *slot);
            }
        }

        let furn_len = self.furnaces.len().min(MAX_TILE_ENTITIES) as u16;
        raw.extend_from_slice(&furn_len.to_le_bytes());
        for f in self.furnaces.iter().take(furn_len as usize) {
            raw.extend_from_slice(&f.x.to_le_bytes());
            raw.extend_from_slice(&f.y.to_le_bytes());
            raw.extend_from_slice(&f.z.to_le_bytes());
            write_opt_stack(&mut raw, f.data.input);
            write_opt_stack(&mut raw, f.data.fuel);
            write_opt_stack(&mut raw, f.data.output);
            raw.extend_from_slice(&f.data.burn_time_remaining.to_le_bytes());
            raw.extend_from_slice(&f.data.burn_time_total.to_le_bytes());
            raw.extend_from_slice(&f.data.cook_progress.to_le_bytes());
        }

        let mark_len = self.markers.len().min(MAX_MARKERS) as u16;
        raw.extend_from_slice(&mark_len.to_le_bytes());
        for m in self.markers.iter().take(mark_len as usize) {
            write_str(&mut raw, &m.name);
            raw.extend_from_slice(&m.offset.x.to_le_bytes());
            raw.extend_from_slice(&m.offset.y.to_le_bytes());
            raw.extend_from_slice(&m.offset.z.to_le_bytes());
        }

        let mut out = Vec::with_capacity(SCHEMATIC_MAGIC.len() + raw.len() / 2);
        out.extend_from_slice(SCHEMATIC_MAGIC);
        let mut enc = ZlibEncoder::new(out, Compression::fast());
        enc.write_all(&raw)
            .map_err(|e| format!("Failed to compress schematic: {e}"))?;
        enc.finish()
            .map_err(|e| format!("Failed to finalize schematic: {e}"))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < SCHEMATIC_MAGIC.len() || &bytes[..8] != SCHEMATIC_MAGIC {
            return Err("Invalid schematic magic (expected RCSCHEM1)".to_string());
        }
        let mut dec = ZlibDecoder::new(&bytes[8..]);
        let mut raw = Vec::new();
        let mut limited = dec.take((MAX_DECOMPRESSED_BYTES + 1) as u64);
        limited
            .read_to_end(&mut raw)
            .map_err(|e| format!("Failed to decompress schematic: {e}"))?;
        if raw.len() > MAX_DECOMPRESSED_BYTES {
            return Err("Decompressed schematic exceeds 16 MiB cap".to_string());
        }

        let mut c = Cursor::new(&raw);
        let width = c.read_u16()?;
        let height = c.read_u16()?;
        let depth = c.read_u16()?;
        let ox = c.read_i16()? as i32;
        let oy = c.read_i16()? as i32;
        let oz = c.read_i16()? as i32;

        let vol = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(depth as usize))
            .ok_or_else(|| "Schematic dimensions overflow".to_string())?;
        if vol == 0 || vol > MAX_SCHEMATIC_VOLUME {
            return Err("Schematic volume exceeds limit".to_string());
        }

        let pal_len = c.read_u16()? as usize;
        if pal_len == 0 || pal_len > MAX_PALETTE_ENTRIES {
            return Err("Schematic palette size out of bounds".to_string());
        }
        let mut palette = Vec::with_capacity(pal_len);
        for _ in 0..pal_len {
            palette.push(c.read_str()?);
        }

        let mut blocks = Vec::with_capacity(vol);
        for _ in 0..vol {
            let idx = c.read_u16()?;
            if (idx as usize) >= pal_len {
                return Err("Schematic palette index out of range".to_string());
            }
            blocks.push(idx);
        }

        let has_meta = c.read_u8()? != 0;
        let fluid_meta = if has_meta {
            Some(c.read_bytes(vol)?.to_vec())
        } else {
            None
        };

        let chest_len = c.read_u16()? as usize;
        if chest_len > MAX_TILE_ENTITIES {
            return Err("Schematic chest count exceeds limit".to_string());
        }
        let mut chests = Vec::with_capacity(chest_len);
        for _ in 0..chest_len {
            let x = c.read_u16()?;
            let y = c.read_u16()?;
            let z = c.read_u16()?;
            let mut items = [None; 27];
            for slot in &mut items {
                *slot = read_opt_stack(&mut c)?;
            }
            chests.push(SchematicChest {
                x,
                y,
                z,
                data: ChestData { items },
            });
        }

        let furn_len = c.read_u16()? as usize;
        if furn_len > MAX_TILE_ENTITIES {
            return Err("Schematic furnace count exceeds limit".to_string());
        }
        let mut furnaces = Vec::with_capacity(furn_len);
        for _ in 0..furn_len {
            let x = c.read_u16()?;
            let y = c.read_u16()?;
            let z = c.read_u16()?;
            let input = read_opt_stack(&mut c)?;
            let fuel = read_opt_stack(&mut c)?;
            let output = read_opt_stack(&mut c)?;
            let burn_time_remaining = c.read_f32()?;
            let burn_time_total = c.read_f32()?;
            let cook_progress = c.read_f32()?;
            furnaces.push(SchematicFurnace {
                x,
                y,
                z,
                data: FurnaceData {
                    input,
                    fuel,
                    output,
                    burn_time_remaining,
                    burn_time_total,
                    cook_progress,
                },
            });
        }

        let mark_len = c.read_u16()? as usize;
        if mark_len > MAX_MARKERS {
            return Err("Schematic marker count exceeds limit".to_string());
        }
        let mut markers = Vec::with_capacity(mark_len);
        for _ in 0..mark_len {
            let name = c.read_str()?;
            let mx = c.read_i32()?;
            let my = c.read_i32()?;
            let mz = c.read_i32()?;
            markers.push(SchematicMarker {
                name,
                offset: IVec3::new(mx, my, mz),
            });
        }

        Ok(Self {
            width,
            height,
            depth,
            origin_offset: IVec3::new(ox, oy, oz),
            palette,
            blocks,
            fluid_meta,
            chests,
            furnaces,
            markers,
        })
    }
}

fn write_str(buf: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let len = b.len().min(u16::MAX as usize) as u16;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&b[..len as usize]);
}

fn write_opt_stack(buf: &mut Vec<u8>, stack: Option<ItemStack>) {
    match stack {
        Some(s) if s.block != BlockId::Air && s.count > 0 => {
            buf.push(1);
            buf.push(s.block.to_u8());
            buf.push(s.count);
            buf.extend_from_slice(&s.durability.to_le_bytes());
            buf.extend_from_slice(&s.meta_id.to_le_bytes());
        }
        _ => buf.push(0),
    }
}

fn read_opt_stack(c: &mut Cursor<'_>) -> Result<Option<ItemStack>, String> {
    if c.read_u8()? == 0 {
        return Ok(None);
    }
    let block = BlockId::from_u8(c.read_u8()?);
    let count = c.read_u8()?;
    let durability = c.read_u16()?;
    let meta_id = c.read_u32()?;
    Ok((block != BlockId::Air && count > 0)
        .then_some(ItemStack::with_meta(block, count, durability, meta_id)))
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.data.len() {
            return Err("Unexpected EOF in schematic payload".to_string());
        }
        let out = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.read_bytes(2)?.try_into().unwrap()))
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.read_bytes(2)?.try_into().unwrap()))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.read_bytes(4)?.try_into().unwrap()))
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.read_bytes(4)?.try_into().unwrap()))
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        let v = f32::from_le_bytes(self.read_bytes(4)?.try_into().unwrap());
        if !v.is_finite() {
            return Err("Non-finite float in schematic".to_string());
        }
        Ok(v)
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u16()? as usize;
        let b = self.read_bytes(len)?;
        Ok(String::from_utf8_lossy(b).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcschem1_roundtrip_rotation_chests_and_markers() {
        let mut grid: HashMap<IVec3, (BlockId, u8)> = HashMap::new();
        grid.insert(IVec3::new(0, 10, 0), (BlockId::Grass, 0));
        grid.insert(IVec3::new(2, 10, 0), (BlockId::GoldBlock, 0));
        grid.insert(IVec3::new(1, 11, 1), (BlockId::Chest, 3));

        let mut chest = ChestData::new();
        chest.items[0] = Some(ItemStack::with_meta(BlockId::Diamond, 4, 0, 9));

        let schem = Schematic::capture_from_fn(
            IVec3::new(0, 10, 0),
            IVec3::new(2, 11, 1),
            |p| grid.get(&p).copied().unwrap_or((BlockId::Air, 0)),
            vec![(IVec3::new(1, 11, 1), chest.clone())],
            Vec::new(),
            vec![("spawn_red".to_string(), IVec3::new(2, 11, 0))],
        )
        .unwrap();

        let encoded = schem.encode().unwrap();
        assert_eq!(&encoded[..8], SCHEMATIC_MAGIC);
        let decoded = Schematic::decode(&encoded).unwrap();
        assert_eq!(decoded, schem);

        let mut target: HashMap<IVec3, (BlockId, u8)> = HashMap::new();
        let res = decoded.paste_into_fn(
            IVec3::new(100, 20, 50),
            SchematicRotation::Deg90,
            true,
            |p, b, m| {
                target.insert(p, (b, m));
            },
        );
        // width=3, depth=2; Deg90 maps (lx, lz) -> (depth - 1 - lz, lx)
        // (0,0)->(1,0), (2,0)->(1,2), (1,1)->(0,1)
        assert_eq!(res.placed_blocks, 3);
        assert_eq!(target.get(&IVec3::new(101, 20, 50)), Some(&(BlockId::Grass, 0)));
        assert_eq!(target.get(&IVec3::new(101, 20, 52)), Some(&(BlockId::GoldBlock, 0)));
        assert_eq!(target.get(&IVec3::new(100, 21, 51)), Some(&(BlockId::Chest, 3)));
        assert_eq!(res.chests.len(), 1);
        assert_eq!(res.chests[0].0, IVec3::new(100, 21, 51));
        assert_eq!(res.chests[0].1.items[0], chest.items[0]);
        assert_eq!(
            res.markers,
            vec![("spawn_red".to_string(), IVec3::new(101, 21, 52))]
        );
    }
}
