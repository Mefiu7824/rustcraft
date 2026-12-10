//! Testy jednostkowe kategorii muzyki, manifestu `soundtracks/`, dekodowania Ogg Opus i powiadomień `MusicToast`.

use std::fs;

use super::*;
use crate::features::audio::sound::SoundSample;
use crate::platform::capabilities;

#[test]
fn test_soundtrack_category_parsing_and_properties() {
    assert_eq!(SoundtrackCategory::parse("creative"), SoundtrackCategory::Creative);
    assert_eq!(SoundtrackCategory::parse("CREATIVE"), SoundtrackCategory::Creative);
    assert_eq!(SoundtrackCategory::parse("survival"), SoundtrackCategory::Survival);
    assert_eq!(SoundtrackCategory::parse("menu"), SoundtrackCategory::Menu);
    assert_eq!(SoundtrackCategory::parse("main_menu"), SoundtrackCategory::Menu);
    assert_eq!(SoundtrackCategory::parse("uncategorized"), SoundtrackCategory::Uncategorized);
    assert_eq!(SoundtrackCategory::parse("anything_else"), SoundtrackCategory::Uncategorized);

    assert_eq!(SoundtrackCategory::Creative.name(), "creative");
    assert_eq!(SoundtrackCategory::Survival.name(), "survival");
    assert_eq!(SoundtrackCategory::Menu.name(), "menu");
    assert_eq!(SoundtrackCategory::Uncategorized.name(), "uncategorized");
}

#[test]
fn test_soundtrack_manifest_parsing() {
    let mgr = SoundtrackManager::new("soundtracks");
    assert!(!mgr.tracks.is_empty(), "Should have discovered soundtrack tracks");

    let creative_track = mgr.tracks.iter().find(|t| t.id == "creative_calm");
    assert!(creative_track.is_some(), "creative_calm track must exist");
    let ct = creative_track.unwrap();
    assert!(ct.matches_category(SoundtrackCategory::Creative));
    assert!(!ct.matches_category(SoundtrackCategory::Survival));

    let wanderer_track = mgr.tracks.iter().find(|t| t.id == "wanderer");
    assert!(wanderer_track.is_some(), "wanderer track must exist");
    let wt = wanderer_track.unwrap();
    assert!(wt.matches_category(SoundtrackCategory::Creative));
    assert!(wt.matches_category(SoundtrackCategory::Survival));
    assert!(wt.matches_category(SoundtrackCategory::Menu));
}

#[test]
fn test_embedded_soundtracks_load_without_filesystem_assets() {
    if !capabilities().is_desktop {
        return;
    }
    assert!(!crate::embedded_assets::SOUNDTRACKS.is_empty());
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp_dir = std::env::temp_dir().join(format!(
        "rustcraft-embedded-soundtracks-{}-{unique}",
        std::process::id()
    ));
    let mut manager = SoundtrackManager::new(&temp_dir);
    let embedded_track = manager
        .tracks
        .iter_mut()
        .find(|track| track.embedded_data.is_some())
        .expect("embedded track should be registered");

    let sample = embedded_track
        .load_sample()
        .expect("embedded audio should decode");
    assert!(!sample.data.is_empty());
    drop(manager);
    fs::remove_dir_all(temp_dir).expect("temporary soundtrack directory should be removed");
}

#[test]
fn test_embedded_soundtrack_preloads_for_startup_menu() {
    if !capabilities().is_desktop {
        return;
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let temp_dir = std::env::temp_dir().join(format!(
        "rustcraft-embedded-intro-{}-{unique}",
        std::process::id()
    ));
    let mut manager = SoundtrackManager::new(&temp_dir);

    manager.preload_intro(SoundtrackCategory::Menu);
    let intro_idx = manager
        .pending_intro
        .expect("embedded music should preload for menu");
    assert!(manager.tracks[intro_idx].sample.is_some());

    drop(manager);
    fs::remove_dir_all(temp_dir).expect("temporary soundtrack directory should be removed");
}

#[test]
fn test_ogg_opus_decoding_roundtrip() {
    let mut encoder =
        opus_pure::OpusEncoder::new(48000, 2, opus_pure::Application::Audio).unwrap();
    let head = opus_pure::OpusHead::for_encoder(&encoder, 48000);
    let mut writer = opus_pure::OggOpusWriter::new(Vec::new(), head).unwrap();

    let frame_size = 960;
    let mut pcm_in = Vec::with_capacity(frame_size * 2);
    for i in 0..frame_size {
        let t = i as f32 / 48000.0;
        let val = (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.5;
        pcm_in.push(val);
        pcm_in.push(val * 0.8);
    }

    let mut packet_buf = vec![0u8; 1000];
    let pkt_len = encoder.encode(&pcm_in, frame_size, &mut packet_buf).unwrap();
    writer.write_packet(&packet_buf[..pkt_len]).unwrap();
    let ogg_bytes = writer.finish().unwrap();

    let sample =
        SoundSample::from_file_bytes(&ogg_bytes).expect("Failed to decode Ogg Opus stream");
    assert_eq!(sample.channels, 2, "Decoded sample must be stereo");
    assert_eq!(sample.sample_rate, 48000);
    assert!(!sample.data.is_empty(), "Must contain decoded audio frames");
}

#[test]
fn test_music_toast_lifecycle_and_rendering() {
    let mut toast = MusicToast::default();
    assert!(!toast.visible);

    toast.show("Calm Horizon", "RustCraft", SoundtrackCategory::Creative);
    assert!(toast.visible);
    assert_eq!(toast.title, "Calm Horizon");
    assert_eq!(toast.category_name, "Creative");

    toast.update(2.0);
    let mut fb = vec![0u32; 800 * 600];
    toast.draw(&mut fb, 800, 600, false, Some(0.4), Some(180.0));

    let painted_pixels = fb.iter().filter(|&&p| p != 0).count();
    assert!(
        painted_pixels > 100,
        "Toast must paint visible pixels to framebuffer"
    );

    toast.update(2.0);
    assert!(toast.visible);
    assert!(toast.timer <= 3.1);

    toast.update(4.0);
    assert!(!toast.visible);

    let mut fb_pause = vec![0u32; 800 * 600];
    toast.draw(&mut fb_pause, 800, 600, true, Some(0.75), Some(200.0));
    let painted_pause = fb_pause.iter().filter(|&&p| p != 0).count();
    assert!(
        painted_pause > 100,
        "Forced toast on pause menu must render pixels"
    );
}

#[test]
fn test_decode_user_opus_if_present() {
    let path = "soundtracks/uncategorized/Buant Groove.opus";
    if std::path::Path::new(path).exists() {
        let bytes = fs::read(path).unwrap();
        let sample = SoundSample::from_file_bytes(&bytes).unwrap();
        assert_eq!(sample.channels, 2);
        assert_eq!(sample.sample_rate, 48000);
        assert!(!sample.data.is_empty());
    }
}

#[test]
fn test_uncategorized_random_shuffling_and_no_repeats() {
    let mut mgr = SoundtrackManager::new("soundtracks");
    let uncategorized_indices: Vec<usize> = mgr
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.categories.contains(&SoundtrackCategory::Uncategorized))
        .map(|(i, _)| i)
        .collect();

    assert!(
        uncategorized_indices.len() >= 3,
        "Expected at least 3 uncategorized tracks"
    );

    mgr.set_seed(0x12345678);
    mgr.refill_uncategorized_queue(&uncategorized_indices);
    let order_1 = mgr.uncategorized_queue.clone();

    mgr.set_seed(0x87654321);
    mgr.refill_uncategorized_queue(&uncategorized_indices);
    let order_2 = mgr.uncategorized_queue.clone();

    assert_ne!(
        order_1, order_2,
        "Different PRNG seeds must yield different random playlist orders"
    );

    assert_eq!(order_1.len(), uncategorized_indices.len());
    for idx in &uncategorized_indices {
        assert!(
            order_1.contains(idx),
            "Shuffle queue must contain all tracks without dropping any"
        );
    }
}

#[test]
fn external_playback_shows_toast_once_per_track_and_updates_progress() {
    let mut mgr = SoundtrackManager::new("soundtracks");
    assert!(!mgr.toast.visible);

    mgr.set_external_playback(
        true,
        "Arctic Silence",
        "RustCraft",
        SoundtrackCategory::Uncategorized,
        0.05,
        180.0,
    );
    assert!(mgr.toast.visible);
    assert_eq!(mgr.toast.title, "Arctic Silence");
    assert_eq!(mgr.toast.artist, "RustCraft");

    // Progress updates on the same track must not re-show a dismissed toast.
    mgr.toast.visible = false;
    mgr.set_external_playback(
        true,
        "Arctic Silence",
        "RustCraft",
        SoundtrackCategory::Uncategorized,
        0.50,
        180.0,
    );
    assert!(!mgr.toast.visible);
}

fn make_dummy_track(rel: &str) -> SoundtrackTrack {
    static DUMMY_BYTES: [u8; 4] = [0, 0, 0, 0];
    SoundtrackTrack {
        id: rel.to_string(),
        title: rel.to_string(),
        artist: "Test".to_string(),
        file_path: std::path::PathBuf::from("soundtracks").join(rel),
        categories: vec![SoundtrackCategory::Uncategorized],
        sample: None,
        embedded_data: Some(&DUMMY_BYTES),
    }
}

#[test]
fn playlist_parses_valid_config_handles_unknown_biomes_and_orders_priority() {
    use crate::features::world::Biome;

    let json = r#"
    {
      "version": 1,
      "default_gap_seconds": [10.0, 20.0],
      "rules": [
        {
          "id": "low_fallback",
          "priority": 0,
          "trigger": { "type": "any" },
          "tracks": ["*"]
        },
        {
          "id": "forests",
          "priority": 15,
          "trigger": { "type": "biome", "biomes": ["forest", "birch_forest", "FakeBiomeXYZ"] },
          "tracks": [
            "uncategorized/a.opus",
            { "file": "uncategorized/b.opus", "weight": 3.0 }
          ],
          "gap_seconds": [5.0, 8.0]
        },
        {
          "id": "future_event",
          "priority": 50,
          "trigger": { "type": "event", "event": "boss" },
          "tracks": ["uncategorized/c.opus"]
        }
      ]
    }
    "#;

    let cfg = PlaylistConfig::parse(json).expect("valid playlist should parse");
    assert_eq!(cfg.version, 1);
    assert_eq!(cfg.default_gap_seconds, Some((10.0, 20.0)));
    // Sorted by priority descending: future_event (50), forests (15), low_fallback (0).
    assert_eq!(cfg.rules.len(), 3);
    assert_eq!(cfg.rules[0].id, "future_event");
    assert_eq!(cfg.rules[1].id, "forests");
    assert_eq!(cfg.rules[2].id, "low_fallback");
    assert_eq!(
        cfg.rules[1].trigger,
        PlaylistTrigger::Biome(vec![Biome::Forest, Biome::BirchForest])
    );

    let tracks = vec![
        make_dummy_track("uncategorized/a.opus"),
        make_dummy_track("uncategorized/b.opus"),
        make_dummy_track("uncategorized/c.opus"),
    ];
    let base = std::path::Path::new("soundtracks");

    let (pool, gap) = cfg
        .resolve_pool(Some(Biome::BirchForest), &tracks, base)
        .expect("BirchForest should match forests rule");
    assert_eq!(pool, vec![(0, 1.0), (1, 3.0)]);
    assert_eq!(gap, Some((5.0, 8.0)));

    // Desert falls back to `any` wildcard with default_gap_seconds.
    let (desert_pool, desert_gap) = cfg
        .resolve_pool(Some(Biome::Desert), &tracks, base)
        .expect("Desert should match fallback rule");
    assert_eq!(desert_pool.len(), 3);
    assert_eq!(desert_gap, Some((10.0, 20.0)));
}

#[test]
fn playlist_rejects_invalid_json_and_skips_missing_tracks() {
    use crate::features::world::Biome;

    assert!(PlaylistConfig::parse("{ not valid json").is_err());
    assert!(PlaylistConfig::parse(r#"{ "version": 99, "rules": [] }"#).is_err());

    let json = r#"
    {
      "version": 1,
      "rules": [
        {
          "id": "missing_only",
          "priority": 20,
          "trigger": { "type": "biome", "biomes": ["Desert"] },
          "tracks": ["does_not_exist.opus"]
        },
        {
          "id": "fallback",
          "priority": 0,
          "trigger": { "type": "any" },
          "tracks": ["present.opus"]
        }
      ]
    }
    "#;
    let cfg = PlaylistConfig::parse(json).expect("playlist with missing track still parses");
    let tracks = vec![make_dummy_track("uncategorized/present.opus")];
    let (pool, _) = cfg
        .resolve_pool(Some(Biome::Desert), &tracks, std::path::Path::new("soundtracks"))
        .expect("missing-only higher priority rule must fall through to fallback rule");
    assert_eq!(pool, vec![(0, 1.0)]);
}

#[test]
fn playlist_weighted_selection_avoids_immediate_repeat_and_respects_weights() {
    let pool = vec![(0, 1.0), (1, 9.0)];
    // Avoiding immediate repeat of 1 must force 0 regardless of weight.
    assert_eq!(PlaylistConfig::pick_weighted_track(&pool, Some(1), 0.99), Some(0));
    assert_eq!(PlaylistConfig::pick_weighted_track(&pool, Some(0), 0.01), Some(1));

    // Without repeat restriction, weight 9:1 puts 0 in [0.0, 0.1) and 1 in [0.1, 1.0).
    assert_eq!(PlaylistConfig::pick_weighted_track(&pool, None, 0.05), Some(0));
    assert_eq!(PlaylistConfig::pick_weighted_track(&pool, None, 0.50), Some(1));
}

#[test]
fn shipped_default_playlist_parses_and_does_not_cut_playing_track_on_biome_change() {
    use crate::features::world::Biome;

    let mut mgr = SoundtrackManager::new("soundtracks");
    assert!(
        mgr.playlist.is_some(),
        "Shipped soundtracks/playlist.json must load cleanly"
    );
    mgr.current_track_idx = Some(0);
    mgr.set_current_biome(Some(Biome::Desert));
    assert_eq!(
        mgr.current_track_idx,
        Some(0),
        "Changing biome must not cut or clear the currently playing track"
    );

    // Invalid playlist string falls back cleanly without crashing.
    assert!(!mgr.load_playlist_str("{{{bad", "bad_test"));
    assert!(mgr.playlist.is_none());
}

#[test]
fn shipped_playlist_isolates_where_the_cavern_breathes_to_rether_only() {
    use crate::features::world::{Biome, DimensionId};

    let mut mgr = SoundtrackManager::new("soundtracks");
    assert!(
        mgr.playlist.is_some(),
        "Shipped soundtracks/playlist.json must load"
    );

    let cavern_idx = mgr
        .tracks
        .iter()
        .position(|t| {
            t.file_path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("where the cavern breathes")
        })
        .expect("Where the Cavern Breathes.opus must be registered");

    // Weryfikacja dekodowania pliku Opus wgranego przez użytkownika.
    let decoded = mgr.tracks[cavern_idx]
        .load_sample()
        .expect("Where the Cavern Breathes.opus must decode cleanly");
    assert!(!decoded.data.is_empty());

    let playlist = mgr.playlist.as_ref().unwrap();
    assert!(
        playlist.is_track_exclusive_to_other_dimension(
            &mgr.tracks[cavern_idx],
            &mgr.base_dir,
            DimensionId::Overworld
        ),
        "Where the Cavern Breathes must be marked exclusive to Rether when resolving Overworld"
    );

    // W Retherze pula zawiera Where the Cavern Breathes i wyłącznie utwory przypisane do Retheru, z przerwą 12–35 s.
    let (rether_pool, rether_gap) = playlist
        .resolve_pool_for_dimension(DimensionId::Rether, None, &mgr.tracks, &mgr.base_dir)
        .expect("Rether playlist must resolve a non-empty pool");
    assert!(
        rether_pool.iter().any(|&(idx, w)| idx == cavern_idx && w > 0.0),
        "Rether pool must include Where the Cavern Breathes (got {rether_pool:?})"
    );
    let rether_indices: Vec<usize> = rether_pool.iter().map(|&(idx, _)| idx).collect();
    for &idx in &rether_indices {
        assert!(
            playlist.is_track_exclusive_to_dimension(
                &mgr.tracks[idx],
                &mgr.base_dir,
                DimensionId::Rether
            ),
            "Every track in Rether pool must be exclusive to Rether (got {:?})",
            mgr.tracks[idx].file_path
        );
    }
    assert_eq!(rether_gap, Some((12.0, 35.0)));

    // W Overworldzie (zarówno fallback None, jak i biomy) żaden utwór Retheru nigdy nie może się pojawić.
    for biome in [
        None,
        Some(Biome::Plains),
        Some(Biome::Desert),
        Some(Biome::Forest),
        Some(Biome::Swamp),
        Some(Biome::Mountain),
        Some(Biome::Ocean),
        Some(Biome::SnowyTundra),
    ] {
        let (ow_pool, _) = playlist
            .resolve_pool_for_dimension(DimensionId::Overworld, biome, &mgr.tracks, &mgr.base_dir)
            .expect("Overworld playlist must resolve a pool");
        assert!(
            !ow_pool.iter().any(|(idx, _)| rether_indices.contains(idx)),
            "Rether-only tracks must NEVER appear in Overworld pool (biome={biome:?})"
        );
    }

    // Także w Menu żaden utwór Retheru nie może zostać wylosowany.
    for seed in 1..20u32 {
        mgr.set_seed(seed * 7919);
        let picked = mgr
            .choose_next_index_for_dimension(DimensionId::Overworld, SoundtrackCategory::Menu)
            .expect("Menu must pick an Overworld track");
        assert!(
            !rether_indices.contains(&picked),
            "Menu must never pick a Rether-only track (picked {:?})",
            mgr.tracks[picked].file_path
        );
    }
}

#[test]
fn dimension_session_activates_rether_on_first_visit_and_resets_on_menu() {
    use crate::features::audio::engine::AudioEngine;
    use crate::features::world::DimensionId;

    let mut mgr = SoundtrackManager::new("soundtracks");
    let mut audio = AudioEngine::new();

    // Wstępnie podkładamy lekkie próbki w pamięci, aby test nie czekał na wątek dekodera.
    let tiny = std::sync::Arc::new(SoundSample::new(vec![0.1; 4800], 48_000, 2));
    for track in &mut mgr.tracks {
        track.sample = Some(std::sync::Arc::clone(&tiny));
    }

    // 1. Start gry w Overworldzie: Overworld aktywny, Rether uśpiony aż do 1. wejścia!
    mgr.update_for_dimension(
        0.016,
        SoundtrackCategory::Survival,
        DimensionId::Overworld,
        &mut audio,
        0.8,
        false,
    );
    assert!(mgr.in_gameplay);
    assert!(mgr.overworld_channel.activated);
    assert!(
        !mgr.rether_channel.activated,
        "Rether music must stay dormant until first entry into Rether in the session"
    );

    // 2. Pierwsze wejście portalem do Retheru: natychmiast aktywuje i uruchamia utwór Retheru!
    mgr.transition_to_dimension(DimensionId::Rether, SoundtrackCategory::Survival, true, &mut audio);
    assert_eq!(mgr.active_dimension, DimensionId::Rether);
    assert!(mgr.rether_channel.activated);
    let rether_idx = mgr
        .rether_channel
        .current_track_idx
        .expect("First visit to Rether must start Rether music immediately");
    let playlist = mgr
        .playlist
        .as_ref()
        .expect("Shipped soundtracks/playlist.json must load");
    let (rether_pool, _) = playlist
        .resolve_pool_for_dimension(DimensionId::Rether, None, &mgr.tracks, &mgr.base_dir)
        .expect("Rether playlist must resolve a non-empty pool");
    assert!(
        rether_pool.iter().any(|&(idx, _)| idx == rether_idx)
            && playlist.is_track_exclusive_to_dimension(
                &mgr.tracks[rether_idx],
                &mgr.base_dir,
                DimensionId::Rether
            ),
        "First Rether track must belong exclusively to the Rether playlist (got {:?})",
        mgr.tracks[rether_idx].file_path
    );
    assert!(mgr.overworld_channel.activated, "Overworld channel remains active in background");

    // 3. Powrót do Overworldu: Rether pozostaje aktywny w tle.
    mgr.transition_to_dimension(
        DimensionId::Overworld,
        SoundtrackCategory::Survival,
        true,
        &mut audio,
    );
    assert_eq!(mgr.active_dimension, DimensionId::Overworld);
    assert!(mgr.rether_channel.activated);
    assert!(mgr.overworld_channel.current_track_idx.is_some());

    // 4. Wyjście do Menu resetuje oba kanały wymiarowe na kolejną sesję.
    mgr.update_for_dimension(
        0.016,
        SoundtrackCategory::Menu,
        DimensionId::Overworld,
        &mut audio,
        0.8,
        false,
    );
    assert!(!mgr.in_gameplay);
    assert!(!mgr.overworld_channel.activated);
    assert!(!mgr.rether_channel.activated);
}


