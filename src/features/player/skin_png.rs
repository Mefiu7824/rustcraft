//! Hardened, zero-`unsafe`, platform-agnostic Minecraft PNG skin importer (`import_minecraft_skin_png`).
//! Enforces 64 KiB cap, header-first 64x64 / legacy 64x32 validation, CRC32 verification,
//! bounded zlib decompression, ancillary/APNG chunk stripping, and Minecraft 1.8+ 64x32->64x64 conversion.

use std::io::Read;

use flate2::read::ZlibDecoder;
use flate2::Crc;

use super::skin::{
    RustcraftSkin, SkinError, SkinModelVariant, MAX_SKIN_PNG_BYTES, SKIN_HEIGHT,
    SKIN_LEGACY_HEIGHT, SKIN_RGBA_LEN, SKIN_WIDTH,
};

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn verify_chunk_crc(chunk_type: &[u8; 4], data: &[u8], expected_crc: u32) -> bool {
    let mut crc = Crc::new();
    crc.update(chunk_type);
    crc.update(data);
    crc.sum() == expected_crc
}

#[inline]
fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn unfilter_scanlines(
    raw: &[u8],
    width: usize,
    height: usize,
    bpp: usize,
) -> Result<Vec<u8>, SkinError> {
    let stride = width * bpp;
    let expected = height * (1 + stride);
    if raw.len() != expected {
        return Err(SkinError::TruncatedData);
    }

    let mut out = vec![0u8; height * stride];
    for y in 0..height {
        let src_row_start = y * (1 + stride);
        let filter = raw[src_row_start];
        let src_pixels = &raw[src_row_start + 1..src_row_start + 1 + stride];
        let dst_start = y * stride;

        for x in 0..stride {
            let f = src_pixels[x];
            let left = if x >= bpp { out[dst_start + x - bpp] } else { 0 };
            let up = if y > 0 { out[(y - 1) * stride + x] } else { 0 };
            let up_left = if y > 0 && x >= bpp {
                out[(y - 1) * stride + x - bpp]
            } else {
                0
            };

            out[dst_start + x] = match filter {
                0 => f,
                1 => f.wrapping_add(left),
                2 => f.wrapping_add(up),
                3 => f.wrapping_add((((left as u16) + (up as u16)) / 2) as u8),
                4 => f.wrapping_add(paeth_predictor(left, up, up_left)),
                _ => return Err(SkinError::InvalidFilter),
            };
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn copy_rect_flipped_x(
    rgba: &mut [u8; SKIN_RGBA_LEN],
    src_x: usize,
    src_y: usize,
    dst_x: usize,
    dst_y: usize,
    w: usize,
    h: usize,
) {
    for row in 0..h {
        for col in 0..w {
            let sx = src_x + (w - 1 - col);
            let sy = src_y + row;
            let dx = dst_x + col;
            let dy = dst_y + row;
            let s_idx = (sy * SKIN_WIDTH + sx) * 4;
            let d_idx = (dy * SKIN_WIDTH + dx) * 4;
            rgba[d_idx] = rgba[s_idx];
            rgba[d_idx + 1] = rgba[s_idx + 1];
            rgba[d_idx + 2] = rgba[s_idx + 2];
            rgba[d_idx + 3] = rgba[s_idx + 3];
        }
    }
}

fn force_opaque_rect(rgba: &mut [u8; SKIN_RGBA_LEN], x: usize, y: usize, w: usize, h: usize) {
    for row in y..(y + h) {
        for col in x..(x + w) {
            let idx = (row * SKIN_WIDTH + col) * 4;
            rgba[idx + 3] = 255;
        }
    }
}

/// Converts a legacy 64x32 Minecraft skin buffer (already copied into rows `0..32`)
/// into the standard 64x64 layout by mirroring right leg/arm into left leg/arm slots
/// and clearing overlay regions.
fn upgrade_legacy_64x32_to_64x64(rgba: &mut [u8; SKIN_RGBA_LEN]) {
    // Left leg (16..32, 48..64) copied/mirrored from Right leg (0..16, 16..32)
    copy_rect_flipped_x(rgba, 4, 16, 20, 48, 4, 4);   // top
    copy_rect_flipped_x(rgba, 8, 16, 24, 48, 4, 4);   // bottom
    copy_rect_flipped_x(rgba, 0, 20, 24, 52, 4, 12);  // outer -> left
    copy_rect_flipped_x(rgba, 4, 20, 20, 52, 4, 12);  // front
    copy_rect_flipped_x(rgba, 8, 20, 16, 52, 4, 12);  // inner -> right
    copy_rect_flipped_x(rgba, 12, 20, 28, 52, 4, 12); // back

    // Left arm (32..48, 48..64) copied/mirrored from Right arm (40..56, 16..32)
    copy_rect_flipped_x(rgba, 44, 16, 36, 48, 4, 4);  // top
    copy_rect_flipped_x(rgba, 48, 16, 40, 48, 4, 4);  // bottom
    copy_rect_flipped_x(rgba, 40, 20, 40, 52, 4, 12); // outer -> left
    copy_rect_flipped_x(rgba, 44, 20, 36, 52, 4, 12); // front
    copy_rect_flipped_x(rgba, 48, 20, 32, 52, 4, 12); // inner -> right
    copy_rect_flipped_x(rgba, 52, 20, 44, 52, 4, 12); // back
}

/// Normalizes base-layer opacity to match Minecraft skin rules (inner body opaque, outer overlays keep alpha).
fn enforce_base_layer_opacity(rgba: &mut [u8; SKIN_RGBA_LEN]) {
    force_opaque_rect(rgba, 0, 0, 32, 16);   // Head inner
    force_opaque_rect(rgba, 0, 16, 64, 16);  // Right leg, torso, right arm inner
    force_opaque_rect(rgba, 16, 48, 16, 16); // Left leg inner
    force_opaque_rect(rgba, 32, 48, 16, 16); // Left arm inner
}

/// Validates and converts raw Minecraft skin PNG bytes (64x64 or legacy 64x32)
/// into a normalized `RustcraftSkin`.
///
/// Security invariants:
/// - Rejects payloads > 64 KiB before allocating.
/// - Validates PNG signature and IHDR dimensions/format before decompressing.
/// - Verifies CRC32 on critical chunks and drops all ancillary/metadata/APNG chunks.
/// - Bounds zlib expansion to exact scanline size + 1 byte to defeat decompression bombs.
/// - Rejects truncated data or trailing garbage after `IEND`.
/// - Zero `unsafe`, zero panics on arbitrary attacker input.
pub fn import_minecraft_skin_png(
    bytes: &[u8],
    variant: SkinModelVariant,
) -> Result<RustcraftSkin, SkinError> {
    if bytes.is_empty() {
        return Err(SkinError::EmptyInput);
    }
    if bytes.len() > MAX_SKIN_PNG_BYTES {
        return Err(SkinError::PayloadTooLarge);
    }
    if bytes.len() < PNG_SIGNATURE.len() || bytes[0..8] != PNG_SIGNATURE {
        return Err(SkinError::InvalidMagic);
    }

    let mut pos = 8usize;
    let mut saw_ihdr = false;
    let mut saw_iend = false;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut color_type = 0u8;
    let mut palette: Option<&[u8]> = None;
    let mut trns: Option<&[u8]> = None;
    let mut idat_bytes: Vec<u8> = Vec::new();

    while pos < bytes.len() {
        if saw_iend {
            return Err(SkinError::TrailingGarbage);
        }
        let header_end = pos.checked_add(8).ok_or(SkinError::InvalidChunk)?;
        if header_end > bytes.len() {
            return Err(SkinError::TruncatedData);
        }
        let chunk_len = u32::from_be_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        let chunk_type: [u8; 4] = [
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ];
        let data_start = header_end;
        let data_end = data_start.checked_add(chunk_len).ok_or(SkinError::InvalidChunk)?;
        let crc_end = data_end.checked_add(4).ok_or(SkinError::InvalidChunk)?;
        if crc_end > bytes.len() {
            return Err(SkinError::TruncatedData);
        }
        let data = &bytes[data_start..data_end];
        let expected_crc = u32::from_be_bytes([
            bytes[data_end],
            bytes[data_end + 1],
            bytes[data_end + 2],
            bytes[data_end + 3],
        ]);
        pos = crc_end;

        match &chunk_type {
            b"IHDR" => {
                if saw_ihdr || chunk_len != 13 {
                    return Err(SkinError::MalformedHeader);
                }
                if !verify_chunk_crc(&chunk_type, data, expected_crc) {
                    return Err(SkinError::BadChecksum);
                }
                let w = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let h = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                let bit_depth = data[8];
                let ct = data[9];
                let compression = data[10];
                let filter = data[11];
                let interlace = data[12];

                if w != SKIN_WIDTH as u32
                    || (h != SKIN_HEIGHT as u32 && h != SKIN_LEGACY_HEIGHT as u32)
                {
                    return Err(SkinError::UnsupportedDimensions { width: w, height: h });
                }
                if bit_depth != 8
                    || !matches!(ct, 0 | 2 | 3 | 4 | 6)
                    || compression != 0
                    || filter != 0
                    || interlace != 0
                {
                    return Err(SkinError::UnsupportedFormat);
                }
                saw_ihdr = true;
                width = w as usize;
                height = h as usize;
                color_type = ct;
            }
            b"PLTE" => {
                if !saw_ihdr || !idat_bytes.is_empty() || chunk_len == 0 || chunk_len % 3 != 0 || chunk_len > 768 {
                    return Err(SkinError::InvalidChunk);
                }
                if !verify_chunk_crc(&chunk_type, data, expected_crc) {
                    return Err(SkinError::BadChecksum);
                }
                palette = Some(data);
            }
            b"tRNS" => {
                if !saw_ihdr || !idat_bytes.is_empty() || chunk_len > 256 {
                    return Err(SkinError::InvalidChunk);
                }
                if !verify_chunk_crc(&chunk_type, data, expected_crc) {
                    return Err(SkinError::BadChecksum);
                }
                trns = Some(data);
            }
            b"IDAT" => {
                if !saw_ihdr {
                    return Err(SkinError::MalformedHeader);
                }
                if !verify_chunk_crc(&chunk_type, data, expected_crc) {
                    return Err(SkinError::BadChecksum);
                }
                if idat_bytes.len().saturating_add(data.len()) > MAX_SKIN_PNG_BYTES {
                    return Err(SkinError::PayloadTooLarge);
                }
                idat_bytes.extend_from_slice(data);
            }
            b"IEND" => {
                if !saw_ihdr || chunk_len != 0 {
                    return Err(SkinError::InvalidChunk);
                }
                if !verify_chunk_crc(&chunk_type, data, expected_crc) {
                    return Err(SkinError::BadChecksum);
                }
                saw_iend = true;
            }
            _ => {
                // Critical unknown chunks (uppercase first letter) are invalid per PNG spec;
                // all ancillary chunks (tEXt, zTXt, iTXt, iCCP, acTL, fcTL, fdAT, etc.) are dropped.
                if !saw_ihdr {
                    return Err(SkinError::MalformedHeader);
                }
                if (chunk_type[0] & 0x20) == 0 {
                    return Err(SkinError::InvalidChunk);
                }
            }
        }
    }

    if !saw_ihdr || !saw_iend || idat_bytes.is_empty() {
        return Err(SkinError::TruncatedData);
    }
    if color_type == 3 && palette.is_none() {
        return Err(SkinError::MissingPalette);
    }

    let bpp = match color_type {
        0 | 3 => 1usize,
        4 => 2usize,
        2 => 3usize,
        6 => 4usize,
        _ => return Err(SkinError::UnsupportedFormat),
    };
    let expected_raw = height * (1 + width * bpp);

    let mut decoder = ZlibDecoder::new(idat_bytes.as_slice()).take((expected_raw + 1) as u64);
    let mut raw_scanlines = Vec::with_capacity(expected_raw);
    decoder
        .read_to_end(&mut raw_scanlines)
        .map_err(|_| SkinError::DecompressionFailed)?;
    if raw_scanlines.len() > expected_raw {
        return Err(SkinError::DecompressionBomb);
    }
    if raw_scanlines.len() < expected_raw {
        return Err(SkinError::TruncatedData);
    }
    let mut inner = decoder.into_inner();
    let mut probe = [0u8; 1];
    if matches!(inner.read(&mut probe), Ok(n) if n > 0) {
        return Err(SkinError::DecompressionBomb);
    }

    let pixels = unfilter_scanlines(&raw_scanlines, width, height, bpp)?;
    let mut rgba = Box::new([0u8; SKIN_RGBA_LEN]);

    let pixel_count = width * height;
    match color_type {
        0 => {
            let transparent_gray = trns
                .filter(|t| t.len() == 2)
                .map(|t| u16::from_be_bytes([t[0], t[1]]));
            for i in 0..pixel_count {
                let g = pixels[i];
                let a = if transparent_gray == Some(g as u16) { 0 } else { 255 };
                let d = i * 4;
                rgba[d] = g;
                rgba[d + 1] = g;
                rgba[d + 2] = g;
                rgba[d + 3] = a;
            }
        }
        2 => {
            let transparent_rgb = trns.filter(|t| t.len() == 6).map(|t| {
                (
                    u16::from_be_bytes([t[0], t[1]]),
                    u16::from_be_bytes([t[2], t[3]]),
                    u16::from_be_bytes([t[4], t[5]]),
                )
            });
            for i in 0..pixel_count {
                let s = i * 3;
                let (r, g, b) = (pixels[s], pixels[s + 1], pixels[s + 2]);
                let a = if transparent_rgb == Some((r as u16, g as u16, b as u16)) {
                    0
                } else {
                    255
                };
                let d = i * 4;
                rgba[d] = r;
                rgba[d + 1] = g;
                rgba[d + 2] = b;
                rgba[d + 3] = a;
            }
        }
        3 => {
            let pal = palette.ok_or(SkinError::MissingPalette)?;
            let pal_entries = pal.len() / 3;
            for i in 0..pixel_count {
                let idx = pixels[i] as usize;
                if idx >= pal_entries {
                    return Err(SkinError::InvalidPaletteIndex);
                }
                let a = trns.and_then(|t| t.get(idx).copied()).unwrap_or(255);
                let d = i * 4;
                rgba[d] = pal[idx * 3];
                rgba[d + 1] = pal[idx * 3 + 1];
                rgba[d + 2] = pal[idx * 3 + 2];
                rgba[d + 3] = a;
            }
        }
        4 => {
            for i in 0..pixel_count {
                let s = i * 2;
                let (g, a) = (pixels[s], pixels[s + 1]);
                let d = i * 4;
                rgba[d] = g;
                rgba[d + 1] = g;
                rgba[d + 2] = g;
                rgba[d + 3] = a;
            }
        }
        6 => {
            rgba[..pixel_count * 4].copy_from_slice(&pixels[..pixel_count * 4]);
        }
        _ => return Err(SkinError::UnsupportedFormat),
    }

    if height == SKIN_LEGACY_HEIGHT {
        upgrade_legacy_64x32_to_64x64(&mut rgba);
    }
    enforce_base_layer_opacity(&mut rgba);

    Ok(RustcraftSkin::from_rgba(variant, rgba))
}
