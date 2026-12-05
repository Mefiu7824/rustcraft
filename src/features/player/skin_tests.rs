//! Comprehensive security and format unit tests for Rustcraft skins and Minecraft PNG import.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};

use super::skin::{
    RustcraftSkin, SkinError, SkinModelVariant, MAX_SKIN_PNG_BYTES, SKIN_RGBA_LEN,
};
use super::skin_png::import_minecraft_skin_png;

fn append_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = Crc::new();
    crc.update(chunk_type);
    crc.update(data);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

fn build_test_png(
    width: u32,
    height: u32,
    color_type: u8,
    bit_depth: u8,
    interlace: u8,
    raw_scanlines: &[u8],
    extra_chunks: &[(&[u8; 4], &[u8])],
) -> Vec<u8> {
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(bit_depth);
    ihdr.push(color_type);
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(interlace);
    append_png_chunk(&mut out, b"IHDR", &ihdr);

    for (ty, data) in extra_chunks {
        append_png_chunk(&mut out, ty, data);
    }

    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw_scanlines).unwrap();
    let compressed = enc.finish().unwrap();
    append_png_chunk(&mut out, b"IDAT", &compressed);
    append_png_chunk(&mut out, b"IEND", &[]);
    out
}

pub(crate) fn make_valid_rgba_png(height: usize, fill: [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(height * (1 + 64 * 4));
    for _ in 0..height {
        raw.push(0); // filter None
        for _ in 0..64 {
            raw.extend_from_slice(&fill);
        }
    }
    build_test_png(64, height as u32, 6, 8, 0, &raw, &[])
}

#[test]
fn valid_64x64_rgba_png_imports_and_roundtrips_wire_format() {
    let png = make_valid_rgba_png(64, [40, 120, 210, 180]);
    let skin = import_minecraft_skin_png(&png, SkinModelVariant::Slim)
        .expect("valid 64x64 RGBA PNG must import");
    assert_eq!(skin.variant, SkinModelVariant::Slim);
    // Base head layer forced opaque; hat overlay keeps original alpha.
    assert_eq!(skin.sample_rgba(8, 8), [40, 120, 210, 255]);
    assert_eq!(skin.sample_rgba(40, 8), [40, 120, 210, 180]);

    let wire = skin.encode_wire().expect("RCSK encode should succeed");
    assert_eq!(&wire[0..4], b"RCSK");
    let decoded = RustcraftSkin::decode_wire(&wire).expect("RCSK decode should succeed");
    assert_eq!(decoded, skin);
}

#[test]
fn legacy_64x32_png_upgrades_to_64x64_with_mirrored_left_limbs() {
    let mut raw = Vec::with_capacity(32 * (1 + 64 * 4));
    for y in 0..32usize {
        raw.push(0);
        for x in 0..64usize {
            // Paint right leg front (4..8, 20..32) red and right arm front (44..48, 20..32) green.
            let px = if (4..8).contains(&x) && (20..32).contains(&y) {
                [220, 30, 30, 255]
            } else if (44..48).contains(&x) && (20..32).contains(&y) {
                [30, 200, 50, 255]
            } else {
                [10, 20, 30, 255]
            };
            raw.extend_from_slice(&px);
        }
    }
    let png = build_test_png(64, 32, 6, 8, 0, &raw, &[]);
    let skin = import_minecraft_skin_png(&png, SkinModelVariant::Classic)
        .expect("legacy 64x32 PNG must upgrade cleanly");

    // Left leg front (20..24, 52..64) received right leg front.
    assert_eq!(skin.sample_rgba(20, 52), [220, 30, 30, 255]);
    // Left arm front (36..40, 52..64) received right arm front.
    assert_eq!(skin.sample_rgba(36, 52), [30, 200, 50, 255]);
    // Overlay region (e.g. jacket at 20, 36) remains transparent.
    assert_eq!(skin.sample_rgba(20, 36)[3], 0);
}

#[test]
fn indexed_png_with_plte_and_trns_imports_cleanly() {
    let plte = [255u8, 0, 0, 0, 0, 255];
    let trns = [255u8, 64];
    let mut raw = Vec::with_capacity(64 * (1 + 64));
    for _ in 0..64 {
        raw.push(0);
        for x in 0..64 {
            raw.push(if x < 32 { 0 } else { 1 });
        }
    }
    let png = build_test_png(64, 64, 3, 8, 0, &raw, &[(b"PLTE", &plte), (b"tRNS", &trns)]);
    let skin = import_minecraft_skin_png(&png, SkinModelVariant::Classic)
        .expect("indexed 64x64 PNG must import");
    assert_eq!(skin.sample_rgba(8, 8), [255, 0, 0, 255]);
    assert_eq!(skin.sample_rgba(40, 8), [0, 0, 255, 64]);
}

#[test]
fn ancillary_metadata_and_apng_chunks_are_stripped() {
    let base_png = make_valid_rgba_png(64, [90, 90, 90, 255]);
    let mut raw = Vec::with_capacity(64 * (1 + 64 * 4));
    for _ in 0..64 {
        raw.push(0);
        for _ in 0..64 {
            raw.extend_from_slice(&[90, 90, 90, 255]);
        }
    }
    let png_with_meta = build_test_png(
        64,
        64,
        6,
        8,
        0,
        &raw,
        &[
            (b"tEXt", b"Comment\0<script>alert(1)</script>"),
            (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
            (b"fcTL", &[0; 26]),
        ],
    );
    let clean = import_minecraft_skin_png(&base_png, SkinModelVariant::Classic).unwrap();
    let stripped = import_minecraft_skin_png(&png_with_meta, SkinModelVariant::Classic).unwrap();
    assert_eq!(clean.hash, stripped.hash);
    assert_eq!(clean.rgba, stripped.rgba);
}

#[test]
fn rejects_oversized_wrong_dimensions_bad_format_and_malformed_inputs() {
    // Empty & oversized (> 64 KiB)
    assert_eq!(
        import_minecraft_skin_png(&[], SkinModelVariant::Classic),
        Err(SkinError::EmptyInput)
    );
    let oversized = vec![0u8; MAX_SKIN_PNG_BYTES + 1];
    assert_eq!(
        import_minecraft_skin_png(&oversized, SkinModelVariant::Classic),
        Err(SkinError::PayloadTooLarge)
    );

    // Bad signature
    assert_eq!(
        import_minecraft_skin_png(b"NOTAPNG!", SkinModelVariant::Classic),
        Err(SkinError::InvalidMagic)
    );

    // Wrong dimensions (128x128, 32x32, 64x63) rejected from header before decompression
    let dummy_raw = vec![0u8; 16];
    let bad_dim = build_test_png(128, 128, 6, 8, 0, &dummy_raw, &[]);
    assert_eq!(
        import_minecraft_skin_png(&bad_dim, SkinModelVariant::Classic),
        Err(SkinError::UnsupportedDimensions { width: 128, height: 128 })
    );
    let bad_h = build_test_png(64, 63, 6, 8, 0, &dummy_raw, &[]);
    assert_eq!(
        import_minecraft_skin_png(&bad_h, SkinModelVariant::Classic),
        Err(SkinError::UnsupportedDimensions { width: 64, height: 63 })
    );

    // Interlaced & 16-bit depth rejected
    let interlaced = build_test_png(64, 64, 6, 8, 1, &dummy_raw, &[]);
    assert_eq!(
        import_minecraft_skin_png(&interlaced, SkinModelVariant::Classic),
        Err(SkinError::UnsupportedFormat)
    );
    let depth16 = build_test_png(64, 64, 6, 16, 0, &dummy_raw, &[]);
    assert_eq!(
        import_minecraft_skin_png(&depth16, SkinModelVariant::Classic),
        Err(SkinError::UnsupportedFormat)
    );

    // Truncated PNG
    let valid = make_valid_rgba_png(64, [1, 2, 3, 255]);
    assert_eq!(
        import_minecraft_skin_png(&valid[..valid.len() - 5], SkinModelVariant::Classic),
        Err(SkinError::TruncatedData)
    );

    // Trailing garbage after IEND
    let mut with_garbage = valid.clone();
    with_garbage.extend_from_slice(b"GARBAGE");
    assert_eq!(
        import_minecraft_skin_png(&with_garbage, SkinModelVariant::Classic),
        Err(SkinError::TrailingGarbage)
    );

    // Corrupted CRC32
    let mut bad_crc = valid.clone();
    let flip_idx = bad_crc.len() - 1;
    bad_crc[flip_idx] ^= 0xFF;
    assert_eq!(
        import_minecraft_skin_png(&bad_crc, SkinModelVariant::Classic),
        Err(SkinError::BadChecksum)
    );
}

#[test]
fn rejects_png_and_rcsk_decompression_bombs() {
    // Small compressed stream that expands to 200 KiB of zeros (far exceeding 16,448-byte scanlines)
    let bomb_raw = vec![0u8; 200 * 1024];
    let bomb_png = build_test_png(64, 64, 6, 8, 0, &bomb_raw, &[]);
    assert!(bomb_png.len() < MAX_SKIN_PNG_BYTES, "bomb PNG should be compact on wire");
    assert_eq!(
        import_minecraft_skin_png(&bomb_png, SkinModelVariant::Classic),
        Err(SkinError::DecompressionBomb)
    );

    // RCSK wire decompression bomb
    let mut bomb_wire = Vec::new();
    bomb_wire.extend_from_slice(b"RCSK");
    bomb_wire.push(1);
    bomb_wire.push(0);
    bomb_wire.push(0);
    bomb_wire.push(0);
    let mut enc = ZlibEncoder::new(bomb_wire, Compression::best());
    enc.write_all(&vec![0u8; SKIN_RGBA_LEN + 4096]).unwrap();
    let bomb_wire = enc.finish().unwrap();
    assert_eq!(
        RustcraftSkin::decode_wire(&bomb_wire),
        Err(SkinError::DecompressionBomb)
    );
}
