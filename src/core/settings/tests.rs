//! Unit tests for `GameSettings` and quality/control enums.

use super::*;

#[test]
fn test_leaf_quality_cycling_and_distances() {
    let mut quality = LeafQuality::Fancy;
    assert_eq!(quality.max_distance_sq(), f32::INFINITY);
    assert!(quality.is_fancy());

    quality.cycle(true);
    assert_eq!(quality, LeafQuality::Fast);
    assert_eq!(quality.max_distance_sq(), 0.0);
    assert!(!quality.is_fancy());

    quality.cycle(true);
    assert_eq!(quality, LeafQuality::Near);
    assert_eq!(quality.max_distance_sq(), 256.0);

    quality.cycle(true);
    assert_eq!(quality, LeafQuality::Medium);
    assert_eq!(quality.max_distance_sq(), 1024.0);

    quality.cycle(true);
    assert_eq!(quality, LeafQuality::Far);
    assert_eq!(quality.max_distance_sq(), 4096.0);

    quality.cycle(false);
    assert_eq!(quality, LeafQuality::Medium);
}

#[test]
fn test_control_modes_cycling() {
    let mut sprint = SprintMode::Hold;
    sprint.cycle();
    assert_eq!(sprint, SprintMode::Toggle);
    sprint.cycle();
    assert_eq!(sprint, SprintMode::Hold);

    let mut sneak = SneakMode::Hold;
    sneak.cycle();
    assert_eq!(sneak, SneakMode::Toggle);

    let mut jump = JumpMode::Normal;
    jump.cycle();
    assert_eq!(jump, JumpMode::AutoJump);
    jump.cycle();
    assert_eq!(jump, JumpMode::Normal);
}

#[test]
fn test_invert_axes_toggle() {
    let mut settings = GameSettings::default();
    assert!(!settings.invert_y);
    assert!(!settings.invert_z);

    settings.toggle_invert_y();
    assert!(settings.invert_y);

    settings.toggle_invert_z();
    assert!(settings.invert_z);
}

#[test]
fn test_profiler_server_settings() {
    let mut settings = GameSettings::default();
    assert!(!settings.profiler_server);
    assert_eq!(settings.profiler_server_port, 8080);

    settings.toggle_profiler_server();
    assert!(settings.profiler_server);

    settings.cycle_profiler_server_port(true);
    assert_eq!(settings.profiler_server_port, 8088);

    settings.cycle_profiler_server_port(false);
    assert_eq!(settings.profiler_server_port, 8080);

    settings.cycle_profiler_server_port(false);
    assert_eq!(settings.profiler_server_port, 3000);
}

#[test]
fn test_volume_control_5_percent_and_rounding() {
    let mut settings = GameSettings::default();
    settings.master_volume = 0.83;
    settings.cycle_master_volume(true);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 90);

    settings.master_volume = 0.82;
    settings.cycle_master_volume(true);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 85);

    settings.cycle_master_volume(true);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 90);

    settings.cycle_master_volume(false);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 85);

    settings.master_volume = 1.0;
    settings.cycle_master_volume(true);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 0);

    settings.cycle_master_volume(false);
    assert_eq!((settings.master_volume * 100.0).round() as i32, 100);
}

#[test]
fn test_default_master_volume_is_40_percent_and_preserves_saved_user_volume() {
    let def = GameSettings::default();
    assert_eq!(def.master_volume, 0.4);

    let mut custom = def;
    custom.master_volume = 0.85;
    let encoded = custom.encode_bytes();
    let decoded = GameSettings::decode_bytes(&encoded).expect("valid RCST settings bytes");
    assert_eq!((decoded.master_volume * 100.0).round() as i32, 85);
}

#[test]
fn test_cycle_brightness() {
    let mut settings = GameSettings::default();
    assert_eq!(settings.brightness, 0.5);

    settings.cycle_brightness(true);
    assert_eq!(settings.brightness, 0.75);

    settings.cycle_brightness(true);
    assert_eq!(settings.brightness, 1.0);

    settings.cycle_brightness(true);
    assert_eq!(settings.brightness, 0.0);

    settings.cycle_brightness(false);
    assert_eq!(settings.brightness, 1.0);
}

#[test]
fn test_cycle_render_distance_reaches_128_on_desktop() {
    let mut settings = GameSettings::default();
    settings.render_distance = 16;
    let expected = [24, 32, 48, 64, 96, 128];
    for &tier in &expected {
        settings.cycle_render_distance(true);
        assert_eq!(settings.render_distance, tier);
    }
    settings.cycle_render_distance(true);
    assert_eq!(settings.render_distance, 2);
    settings.cycle_render_distance(false);
    assert_eq!(settings.render_distance, 128);
}

#[test]
fn test_minimap_spawn_protection_persistence_roundtrip() {
    let mut settings = GameSettings::default();
    assert!(settings.minimap_spawn_protection, "spawn protection overlay must default to visible");

    settings.toggle_minimap_spawn_protection();
    assert!(!settings.minimap_spawn_protection);
    let encoded_off = settings.encode_bytes();
    let decoded_off =
        GameSettings::decode_bytes(&encoded_off).expect("valid RCST with explicitly disabled overlay");
    assert!(!decoded_off.minimap_spawn_protection);

    settings.toggle_minimap_spawn_protection();
    assert!(settings.minimap_spawn_protection);
    let encoded_empty_skin = settings.encode_bytes();
    let decoded_empty =
        GameSettings::decode_bytes(&encoded_empty_skin).expect("valid RCST with empty skin");
    assert!(decoded_empty.minimap_spawn_protection);

    settings.skin_file = "custom_skin.png".to_string();
    let encoded_with_skin = settings.encode_bytes();
    let decoded_with_skin =
        GameSettings::decode_bytes(&encoded_with_skin).expect("valid RCST with custom skin");
    assert_eq!(decoded_with_skin.skin_file, "custom_skin.png");
    assert!(decoded_with_skin.minimap_spawn_protection);

    // Truncating the trailing bytes simulates an older settings file and must default to true.
    let legacy_bytes = &encoded_with_skin[..encoded_with_skin.len() - 6];
    let decoded_legacy = GameSettings::decode_bytes(legacy_bytes).expect("legacy RCST bytes");
    assert_eq!(decoded_legacy.skin_file, "custom_skin.png");
    assert!(decoded_legacy.minimap_spawn_protection);
    assert!(decoded_legacy.op_password.is_empty());
    assert!(!decoded_legacy.invert_scroll);
    assert!(decoded_legacy.discord_rich_presence);
    assert!(decoded_legacy.portal_fx);
}

#[test]
fn test_op_password_persistence_roundtrip() {
    let mut settings = GameSettings::default();
    assert!(settings.op_password.is_empty());
    assert!(!settings.invert_scroll);
    settings.op_password = "my-secret-op-pass".to_string();
    settings.toggle_invert_scroll();
    let encoded = settings.encode_bytes();
    let decoded = GameSettings::decode_bytes(&encoded).expect("valid RCST with op_password");
    assert_eq!(decoded.op_password, "my-secret-op-pass");
    assert!(decoded.invert_scroll);
}

#[test]
fn test_entity_lighting_default_and_persistence_roundtrip() {
    let mut settings = GameSettings::default();
    assert!(settings.entity_lighting, "entity_lighting must be enabled by default");

    let encoded_on = settings.encode_bytes();
    assert!(
        GameSettings::decode_bytes(&encoded_on)
            .expect("valid RCST")
            .entity_lighting
    );

    settings.entity_lighting = false;
    let encoded_off = settings.encode_bytes();
    assert!(
        !GameSettings::decode_bytes(&encoded_off)
            .expect("valid RCST")
            .entity_lighting
    );

    // Older settings without trailing entity_lighting + discord_rich_presence + portal_fx bytes must default to true.
    let legacy = &encoded_off[..encoded_off.len() - 3];
    assert!(
        GameSettings::decode_bytes(legacy)
            .expect("legacy RCST")
            .entity_lighting
    );
}

#[test]
fn test_discord_rich_presence_default_and_persistence_roundtrip() {
    let mut settings = GameSettings::default();
    assert!(settings.discord_rich_presence, "discord_rich_presence must be enabled by default");

    let encoded_on = settings.encode_bytes();
    assert!(
        GameSettings::decode_bytes(&encoded_on)
            .expect("valid RCST")
            .discord_rich_presence
    );

    settings.toggle_discord_rich_presence();
    assert!(!settings.discord_rich_presence);
    let encoded_off = settings.encode_bytes();
    assert!(
        !GameSettings::decode_bytes(&encoded_off)
            .expect("valid RCST")
            .discord_rich_presence
    );

    // Older settings without trailing discord_rich_presence + portal_fx bytes must default to true.
    let legacy = &encoded_off[..encoded_off.len() - 2];
    assert!(
        GameSettings::decode_bytes(legacy)
            .expect("legacy RCST")
            .discord_rich_presence
    );
}

#[test]
fn test_portal_fx_default_and_persistence_roundtrip() {
    let mut settings = GameSettings::default();
    assert!(settings.portal_fx, "portal_fx must be enabled by default");

    let encoded_on = settings.encode_bytes();
    assert!(
        GameSettings::decode_bytes(&encoded_on)
            .expect("valid RCST")
            .portal_fx
    );

    settings.portal_fx = false;
    let encoded_off = settings.encode_bytes();
    assert!(
        !GameSettings::decode_bytes(&encoded_off)
            .expect("valid RCST")
            .portal_fx
    );

    // Older settings without trailing portal_fx byte must default to true.
    let legacy = &encoded_off[..encoded_off.len() - 1];
    assert!(
        GameSettings::decode_bytes(legacy)
            .expect("legacy RCST")
            .portal_fx
    );
}


