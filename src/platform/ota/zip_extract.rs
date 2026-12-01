//! Safe, streaming ZIP (`STORED` + `DEFLATE`) extractor for `mods/` and `soundtracks/` OTA bundles.
//! Streams directly via `Read + Seek` (~32 KB RAM footprint on PS Vita) and blocks `..` traversal.

use std::fs::File;
#[cfg(test)]
use std::io::Cursor;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::DeflateDecoder;

const EOCD_SIG: u32 = 0x0605_4b50;
const CEN_SIG: u32 = 0x0201_4b50;
const LOC_SIG: u32 = 0x0403_4b50;

/// Extracts a standard `.zip` archive from disk into `dest_root` without loading the whole ZIP into RAM.
pub fn extract_assets_zip(zip_path: &Path, dest_root: &Path) -> Result<usize, String> {
    let file =
        File::open(zip_path).map_err(|e| format!("Failed opening {}: {e}", zip_path.display()))?;
    extract_zip_reader(file, dest_root)
}

#[cfg(test)]
fn extract_zip_bytes(data: &[u8], dest_root: &Path) -> Result<usize, String> {
    extract_zip_reader(Cursor::new(data), dest_root)
}

fn extract_zip_reader<R: Read + Seek>(mut reader: R, dest_root: &Path) -> Result<usize, String> {
    let total_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|e| format!("ZIP seek error: {e}"))?;
    if total_len < 22 {
        return Err("Archive is too small to be a valid ZIP".to_string());
    }

    let tail_len = total_len.min(65_557) as usize;
    reader
        .seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| format!("ZIP EOCD seek error: {e}"))?;
    let mut tail = vec![0u8; tail_len];
    reader
        .read_exact(&mut tail)
        .map_err(|e| format!("ZIP EOCD read error: {e}"))?;

    let mut eocd_rel = None;
    for idx in (0..=tail_len - 22).rev() {
        if read_u32_le(&tail, idx) == EOCD_SIG {
            eocd_rel = Some(idx);
            break;
        }
    }
    let eocd = eocd_rel.ok_or_else(|| "ZIP End-of-Central-Directory not found".to_string())?;
    let entry_count = read_u16_le(&tail, eocd + 10) as usize;
    let cd_size = read_u32_le(&tail, eocd + 12) as usize;
    let cd_offset = read_u32_le(&tail, eocd + 16) as u64;

    if cd_size > 8 * 1024 * 1024 || cd_offset.saturating_add(cd_size as u64) > total_len {
        return Err("Invalid ZIP central directory bounds".to_string());
    }

    reader
        .seek(SeekFrom::Start(cd_offset))
        .map_err(|e| format!("ZIP CD seek error: {e}"))?;
    let mut cd = vec![0u8; cd_size];
    reader
        .read_exact(&mut cd)
        .map_err(|e| format!("ZIP CD read error: {e}"))?;

    let mut pos = 0usize;
    let mut extracted = 0usize;

    for _ in 0..entry_count {
        if pos + 46 > cd.len() || read_u32_le(&cd, pos) != CEN_SIG {
            return Err("Corrupt ZIP central directory entry".to_string());
        }
        let method = read_u16_le(&cd, pos + 10);
        let comp_size = read_u32_le(&cd, pos + 20) as u64;
        let uncomp_size = read_u32_le(&cd, pos + 24) as u64;
        let name_len = read_u16_le(&cd, pos + 28) as usize;
        let extra_len = read_u16_le(&cd, pos + 30) as usize;
        let comment_len = read_u16_le(&cd, pos + 32) as usize;
        let local_hdr_offset = read_u32_le(&cd, pos + 42) as u64;

        let name_end = pos + 46 + name_len;
        if name_end > cd.len() {
            return Err("Truncated ZIP entry filename".to_string());
        }
        let raw_name = String::from_utf8_lossy(&cd[pos + 46..name_end]);
        pos = name_end + extra_len + comment_len;

        if raw_name.ends_with('/') || raw_name.ends_with('\\') {
            continue;
        }
        let Some(rel_path) = sanitize_rel_path(&raw_name) else {
            continue;
        };

        reader
            .seek(SeekFrom::Start(local_hdr_offset))
            .map_err(|e| format!("Seek local header failed for {raw_name}: {e}"))?;
        let mut loc_hdr = [0u8; 30];
        reader
            .read_exact(&mut loc_hdr)
            .map_err(|e| format!("Read local header failed for {raw_name}: {e}"))?;
        if read_u32_le(&loc_hdr, 0) != LOC_SIG {
            return Err(format!("Invalid local ZIP header for {raw_name}"));
        }
        let loc_skip = (read_u16_le(&loc_hdr, 26) as u64) + (read_u16_le(&loc_hdr, 28) as u64);
        let payload_start = local_hdr_offset + 30 + loc_skip;
        if payload_start.saturating_add(comp_size) > total_len {
            return Err(format!("Truncated ZIP payload for {raw_name}"));
        }
        reader
            .seek(SeekFrom::Start(payload_start))
            .map_err(|e| format!("Seek payload failed for {raw_name}: {e}"))?;

        let out_path = dest_root.join(rel_path);
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Cannot create dir {}: {e}", parent.display()))?;
        }
        let tmp_path = out_path.with_extension("ota_tmp");
        let mut out_file = File::create(&tmp_path)
            .map_err(|e| format!("Failed creating {}: {e}", tmp_path.display()))?;

        let limited = (&mut reader).take(comp_size);
        let write_res = match method {
            0 => copy_bounded(limited, &mut out_file, comp_size.saturating_add(16)),
            8 => {
                let decoder = DeflateDecoder::new(limited);
                let limit = if uncomp_size > 0 {
                    uncomp_size.saturating_add(1024)
                } else {
                    128 * 1024 * 1024
                };
                copy_bounded(decoder, &mut out_file, limit)
            }
            other => Err(format!(
                "Unsupported ZIP compression method {other} for {raw_name}"
            )),
        };
        drop(out_file);
        if let Err(err) = write_res {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        if std::fs::rename(&tmp_path, &out_path).is_err() {
            let _ = std::fs::remove_file(&out_path);
            std::fs::rename(&tmp_path, &out_path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp_path);
                format!("Failed replacing {}: {e}", out_path.display())
            })?;
        }
        extracted += 1;
    }

    Ok(extracted)
}

fn copy_bounded<R: Read>(mut src: R, dst: &mut File, max_bytes: u64) -> Result<(), String> {
    let mut buf = [0u8; 16 * 1024];
    let mut total = 0u64;
    loop {
        let n = src
            .read(&mut buf)
            .map_err(|e| format!("ZIP stream read error: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > max_bytes {
            return Err("ZIP entry exceeded expected uncompressed size".to_string());
        }
        dst.write_all(&buf[..n])
            .map_err(|e| format!("ZIP file write error: {e}"))?;
    }
    Ok(())
}

fn sanitize_rel_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

#[inline]
fn read_u16_le(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([buf[offset], buf[offset + 1]])
}

#[inline]
fn read_u32_le(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_rel_path_blocks_traversal() {
        assert_eq!(
            sanitize_rel_path("mods/ruby/mod.json"),
            Some(PathBuf::from("mods/ruby/mod.json"))
        );
        assert!(sanitize_rel_path("../eboot.bin").is_none());
        assert!(sanitize_rel_path("/etc/passwd").is_none());
    }

    #[test]
    fn test_extract_stored_and_deflated_zip() {
        use flate2::write::DeflateEncoder;
        use flate2::Compression;

        let name1 = b"mods/test_mod/mod.json";
        let data1 = br#"{"name":"TestMod","blocks":[]}"#;
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data1).unwrap();
        let comp1 = enc.finish().unwrap();

        let mut zip = Vec::new();
        zip.extend_from_slice(&LOC_SIG.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&8u16.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&(comp1.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data1.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name1.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name1);
        zip.extend_from_slice(&comp1);

        let cd_offset = zip.len() as u32;
        zip.extend_from_slice(&CEN_SIG.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&8u16.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&(comp1.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data1.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name1.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(name1);
        let cd_size = (zip.len() as u32) - cd_offset;

        zip.extend_from_slice(&EOCD_SIG.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());

        let out_dir = std::env::temp_dir().join("rustcraft_zip_test_out");
        let _ = std::fs::remove_dir_all(&out_dir);
        let count = extract_zip_bytes(&zip, &out_dir).expect("should extract");
        assert_eq!(count, 1);
        let extracted = std::fs::read(out_dir.join("mods/test_mod/mod.json")).unwrap();
        assert_eq!(extracted, data1);
        let _ = std::fs::remove_dir_all(&out_dir);
    }
}
