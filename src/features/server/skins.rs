//! Authoritative server-side player skin validation, rate limiting, SHA-256 deduplicated caching, and sync.
//! Never trusts client validation or forwards raw PNG bytes; strictly binds skins to authenticated player IDs.

use crate::features::net::protocol::{ServerPacket, SkinPayload};
use crate::features::player::{
    import_minecraft_skin_png, SkinModelVariant, MAX_SKIN_PNG_BYTES,
};

use super::core::{ServerCore, ServerOutgoing};

/// Minimum seconds between skin upload requests from the same connection.
pub const SKIN_UPLOAD_COOLDOWN_SECS: f64 = 5.0;
/// Hard cap on distinct cached skins in server memory (~2 MiB upper bound).
pub const MAX_CACHED_SKINS: usize = 128;

#[derive(Clone, Debug)]
pub struct CachedServerSkin {
    pub wire_bytes: Vec<u8>,
    pub ref_count: usize,
}

fn decrement_skin_ref(core: &mut ServerCore, hash: [u8; 32]) {
    let remove = if let Some(entry) = core.skin_cache.get_mut(&hash) {
        entry.ref_count = entry.ref_count.saturating_sub(1);
        entry.ref_count == 0
    } else {
        false
    };
    if remove {
        core.skin_cache.remove(&hash);
    }
}

/// Validates a client's uploaded Minecraft PNG skin, re-encodes it into normalized `RCSK` format,
/// deduplicates it in `core.skin_cache`, binds it to `sender_id`, and broadcasts to all connected players.
pub(super) fn handle_player_skin_upload(
    core: &mut ServerCore,
    sender_id: u32,
    variant_byte: u8,
    raw_png_bytes: &[u8],
) -> Result<(), &'static str> {
    let now = core.sim_time;
    let Some((prev_hash, last_upload)) = core
        .players
        .get(&sender_id)
        .map(|p| (p.skin_hash, p.last_skin_upload_time))
    else {
        return Err("unknown player");
    };

    if now - last_upload < SKIN_UPLOAD_COOLDOWN_SECS {
        return Err("skin upload rate-limited");
    }

    if raw_png_bytes.len() > MAX_SKIN_PNG_BYTES {
        return Err("skin exceeds 64 KiB limit");
    }

    // Empty payload clears the player's custom skin back to default.
    if raw_png_bytes.is_empty() {
        if let Some(p) = core.players.get_mut(&sender_id) {
            p.skin_hash = None;
            p.last_skin_upload_time = now;
        }
        if let Some(old) = prev_hash {
            decrement_skin_ref(core, old);
        }
        core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerSkinSync {
            player_id: sender_id,
            skin_data: SkinPayload(Vec::new()),
        }));
        return Ok(());
    }

    let variant = SkinModelVariant::from_u8(variant_byte).ok_or("invalid skin model variant")?;
    let normalized = import_minecraft_skin_png(raw_png_bytes, variant).map_err(|err| {
        crate::server_warn!(
            "[SKIN] Rejected skin upload from player ID {}: {}",
            sender_id,
            err
        );
        "invalid skin PNG"
    })?;
    let wire_bytes = normalized
        .encode_wire()
        .map_err(|_| "failed to encode normalized skin")?;
    let new_hash = normalized.hash;

    if !core.skin_cache.contains_key(&new_hash) {
        if core.skin_cache.len() >= MAX_CACHED_SKINS {
            core.skin_cache.retain(|_, v| v.ref_count > 0);
        }
        if core.skin_cache.len() >= MAX_CACHED_SKINS {
            return Err("server skin cache is full");
        }
        core.skin_cache.insert(
            new_hash,
            CachedServerSkin {
                wire_bytes: wire_bytes.clone(),
                ref_count: 0,
            },
        );
    }

    if prev_hash != Some(new_hash) {
        if let Some(entry) = core.skin_cache.get_mut(&new_hash) {
            entry.ref_count = entry.ref_count.saturating_add(1);
        }
        if let Some(old) = prev_hash {
            decrement_skin_ref(core, old);
        }
    }

    if let Some(p) = core.players.get_mut(&sender_id) {
        p.skin_hash = Some(new_hash);
        p.last_skin_upload_time = now;
    }

    let payload_to_send = core
        .skin_cache
        .get(&new_hash)
        .map(|entry| entry.wire_bytes.clone())
        .unwrap_or(wire_bytes);

    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerSkinSync {
        player_id: sender_id,
        skin_data: SkinPayload(payload_to_send),
    }));
    Ok(())
}

/// Sends active skins of already-online players to a newly joined player.
pub(super) fn send_existing_skins_to_joiner(core: &mut ServerCore, joiner_id: u32) {
    let existing: Vec<(u32, Vec<u8>)> = core
        .players
        .iter()
        .filter_map(|(&pid, p)| {
            if pid == joiner_id {
                return None;
            }
            let hash = p.skin_hash?;
            let wire = core.skin_cache.get(&hash)?.wire_bytes.clone();
            Some((pid, wire))
        })
        .collect();
    for (pid, wire) in existing {
        core.emit(ServerOutgoing::ToPlayer(
            joiner_id,
            ServerPacket::PlayerSkinSync {
                player_id: pid,
                skin_data: SkinPayload(wire),
            },
        ));
    }
}

/// Releases a disconnecting player's skin reference and frees unreferenced cache entries.
pub(super) fn release_player_skin(core: &mut ServerCore, player_id: u32) {
    let old_hash = core.players.get(&player_id).and_then(|p| p.skin_hash);
    if let Some(hash) = old_hash {
        decrement_skin_ref(core, hash);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::write::ZlibEncoder;
    use flate2::{Compression, Crc};

    use crate::features::net::protocol::{ClientPacket, ServerPacket, SkinPayload};
    use crate::features::player::{RustcraftSkin, SkinModelVariant, MAX_SKIN_PNG_BYTES};
    use crate::features::server::{
        OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
    };

    fn make_test_png(fill: [u8; 4]) -> Vec<u8> {
        let mut raw = Vec::with_capacity(64 * (1 + 64 * 4));
        for _ in 0..64 {
            raw.push(0);
            for _ in 0..64 {
                raw.extend_from_slice(&fill);
            }
        }
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut append = |ty: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(ty);
            out.extend_from_slice(data);
            let mut crc = Crc::new();
            crc.update(ty);
            crc.update(data);
            out.extend_from_slice(&crc.sum().to_be_bytes());
        };
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&64u32.to_be_bytes());
        ihdr.extend_from_slice(&64u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        append(b"IHDR", &ihdr);
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw).unwrap();
        let compressed = enc.finish().unwrap();
        append(b"IDAT", &compressed);
        append(b"IEND", &[]);
        out
    }

    fn new_test_core() -> ServerCore {
        let cfg = ServerCoreConfig {
            level_seed: 777,
            view_distance: 2,
            ..ServerCoreConfig::default()
        };
        ServerCore::new(
            cfg,
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    #[test]
    fn server_reencodes_dedupes_rate_limits_syncs_late_joiners_and_cleans_up_skins() {
        let mut core = new_test_core();
        core.on_player_join(1, "Alice".into(), None, false, false, false, &[]);
        core.drain_outgoing();

        // 1. Corrupt & oversized uploads are rejected without mutating cache or broadcasting.
        assert!(super::handle_player_skin_upload(&mut core, 1, 0, b"bad-png").is_err());
        assert!(super::handle_player_skin_upload(
            &mut core,
            1,
            0,
            &vec![0u8; MAX_SKIN_PNG_BYTES + 1]
        )
        .is_err());
        assert!(super::handle_player_skin_upload(&mut core, 1, 99, &make_test_png([1, 2, 3, 255])).is_err());
        assert!(core.skin_cache.is_empty());
        assert!(core.drain_outgoing().is_empty());

        // 2. Valid PNG upload is normalized to RCSK (never raw PNG) and broadcast for player 1.
        let png = make_test_png([12, 180, 240, 255]);
        core.handle_client_packet(
            1,
            ClientPacket::PlayerSkin {
                variant: SkinModelVariant::Slim.to_u8(),
                png_data: SkinPayload(png.clone()),
            },
            None,
            false,
        )
        .unwrap();
        let out = core.drain_outgoing();
        let synced = out.iter().find_map(|msg| match msg {
            ServerOutgoing::Broadcast(ServerPacket::PlayerSkinSync {
                player_id,
                skin_data,
            }) => Some((*player_id, &skin_data.0)),
            _ => None,
        });
        let (pid, wire) = synced.expect("server must broadcast normalized PlayerSkinSync");
        assert_eq!(pid, 1);
        assert_eq!(&wire[0..4], b"RCSK", "server must never forward raw PNG bytes");
        let decoded = RustcraftSkin::decode_wire(wire).expect("broadcast wire must decode");
        assert_eq!(decoded.variant, SkinModelVariant::Slim);
        assert_eq!(core.skin_cache.len(), 1);

        // 3. Immediate second upload from same player is rate-limited.
        assert!(super::handle_player_skin_upload(&mut core, 1, 0, &png).is_err());

        // 4. Late joiner (Bob) automatically receives Alice's skin on join.
        core.on_player_join(2, "Bob".into(), None, false, false, false, &[]);
        let join_out = core.drain_outgoing();
        assert!(
            join_out.iter().any(|msg| matches!(
                msg,
                ServerOutgoing::ToPlayer(2, ServerPacket::PlayerSkinSync { player_id: 1, skin_data })
                if skin_data.0.starts_with(b"RCSK")
            )),
            "late joiner must receive online players' normalized skins"
        );

        // 5. Bob uploading the identical skin deduplicates by SHA-256 hash (still 1 cache entry, ref_count=2).
        super::handle_player_skin_upload(&mut core, 2, SkinModelVariant::Slim.to_u8(), &png).unwrap();
        assert_eq!(core.skin_cache.len(), 1);
        assert_eq!(core.skin_cache.values().next().unwrap().ref_count, 2);

        // 6. Disconnecting both players frees the skin cache completely.
        core.remove_player(1);
        assert_eq!(core.skin_cache.len(), 1);
        core.remove_player(2);
        assert!(core.skin_cache.is_empty(), "cache entry must be freed when last owner disconnects");
    }
}
