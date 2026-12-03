//! Unit tests for dynamic weather transitions, biome precipitation, and lightning flashes.
//! Migrated from `src/world/weather.rs`.

use crate::core::math::Vec3;

use super::biome::Biome;
use super::weather::{LightningStrike, PrecipitationKind, WeatherState, WeatherType};
use super::{World, WorldGeneratorType};

#[test]
fn test_client_weather_visuals_do_not_advance_authoritative_state() {
    let mut weather = WeatherState::new(100);
    weather.set_weather(WeatherType::Thunder, Some(200.0));
    weather.lightning_timer = 0.01;
    weather.lightning_flash = 1.0;
    weather
        .active_lightning
        .push(LightningStrike::new(Vec3::zero(), 0.2, 1));
    let rng_state = weather.network_rng_state();

    weather.tick_client_visuals(0.1);

    assert_eq!(weather.timer, 200.0);
    assert_eq!(weather.lightning_timer, 0.01);
    assert_eq!(weather.network_rng_state(), rng_state);
    assert_eq!(weather.active_lightning.len(), 1);
    assert!((weather.active_lightning[0].timer - 0.1).abs() < 0.001);
    assert!((weather.lightning_flash - 0.58).abs() < 0.001);
    assert!((weather.rain_strength - 0.1 / 3.5).abs() < 0.001);
    assert!((weather.thunder_strength - 0.1 / 3.5).abs() < 0.001);

    weather.tick_client_visuals(0.2);
    assert!(weather.active_lightning.is_empty());
}

#[test]
fn test_weather_timer_uses_full_random_range() {
    let mut min_normalized = f32::INFINITY;
    let mut max_normalized = f32::NEG_INFINITY;

    for seed in 0..256 {
        let weather = WeatherState::new(seed);
        let normalized = (weather.timer - 600.0) / 900.0;
        min_normalized = min_normalized.min(normalized);
        max_normalized = max_normalized.max(normalized);
    }

    assert!(min_normalized >= 0.0);
    assert!(max_normalized < 1.0);
    assert!(min_normalized < 0.1);
    assert!(max_normalized > 0.9);
}

#[test]
fn test_world_save_roundtrips_weather_and_day_time() {
    let mut world = World::new_with_generator(77, WorldGeneratorType::Superflat);
    world.time_of_day = 321.25;
    world.weather.set_network_state(
        WeatherType::Thunder,
        123.5,
        0.75,
        0.5,
        2.25,
        0.4,
        0x1234_5678_9ABC_DEF0,
        vec![LightningStrike::new(Vec3::new(1.0, 64.0, -2.0), 0.2, 42)],
    );

    let path =
        std::env::temp_dir().join(format!("rustcraft_weather_save_{}.dat", std::process::id()));
    let path_str = path.to_string_lossy().to_string();
    world.save(&path_str).expect("save should preserve weather");
    let loaded = World::load(&path_str).expect("load should preserve weather");
    let _ = std::fs::remove_file(path);

    assert_eq!(loaded.time_of_day, 321.25);
    assert_eq!(loaded.weather.current_type, WeatherType::Thunder);
    assert_eq!(loaded.weather.timer, 123.5);
    assert_eq!(loaded.weather.rain_strength, 0.75);
    assert_eq!(loaded.weather.thunder_strength, 0.5);
    assert_eq!(loaded.weather.lightning_timer, 2.25);
    assert_eq!(loaded.weather.lightning_flash, 0.4);
    assert_eq!(loaded.weather.network_rng_state(), 0x1234_5678_9ABC_DEF0);
    assert_eq!(loaded.weather.active_lightning.len(), 1);
    assert_eq!(
        loaded.weather.active_lightning[0].pos,
        Vec3::new(1.0, 64.0, -2.0)
    );
    assert_eq!(loaded.weather.active_lightning[0].timer, 0.2);
}

#[test]
fn test_old_rustcraft10_save_loads_with_default_weather_state() {
    let world = World::new_with_generator(78, WorldGeneratorType::Superflat);
    let path = std::env::temp_dir().join(format!(
        "rustcraft_old_weather_save_{}.dat",
        std::process::id()
    ));
    let path_str = path.to_string_lossy().to_string();
    world.save(&path_str).expect("save should succeed");

    let mut bytes = std::fs::read(&path).expect("saved world should exist");
    let extension_start = bytes
        .windows(4)
        .rposition(|window| window == b"WTH1")
        .expect("weather extension should be present");
    bytes.truncate(extension_start);
    std::fs::write(&path, bytes).expect("old-format save should be writable");

    let loaded = World::load(&path_str).expect("old RUSTCRAFT10 save should load");
    let _ = std::fs::remove_file(path);

    assert_eq!(loaded.time_of_day, 120.0);
    assert_eq!(loaded.weather.current_type, WeatherType::Clear);
}

#[test]
fn test_weather_state_transitions() {
    let mut weather = WeatherState::new(42);
    assert_eq!(weather.current_type, WeatherType::Clear);
    assert!(!weather.is_raining());
    assert!(!weather.is_thundering());

    // Set rain
    weather.set_weather(WeatherType::Rain, Some(300.0));
    assert_eq!(weather.current_type, WeatherType::Rain);
    assert_eq!(weather.timer, 300.0);

    // Advance 4 seconds: rain_strength should ramp to 1.0
    weather.update(4.0, Vec3::zero(), |_x, _z| 60.0);
    assert!(weather.is_raining());
    assert!((weather.rain_strength - 1.0).abs() < 0.05);

    // Biome precipitation checks
    assert_eq!(
        weather.precipitation_at(Biome::Plains),
        PrecipitationKind::Rain
    );
    assert_eq!(
        weather.precipitation_at(Biome::SnowyTundra),
        PrecipitationKind::Snow
    );
    assert_eq!(
        weather.precipitation_at(Biome::Desert),
        PrecipitationKind::None
    );

    // Bed sleep clear
    weather.clear();
    assert_eq!(weather.current_type, WeatherType::Clear);
    weather.update(4.0, Vec3::zero(), |_x, _z| 60.0);
    assert!(!weather.is_raining());
    assert_eq!(
        weather.precipitation_at(Biome::Plains),
        PrecipitationKind::None
    );
}

#[test]
fn test_thunderstorm_and_lightning_flash() {
    let mut weather = WeatherState::new(100);
    weather.set_weather(WeatherType::Thunder, Some(200.0));
    weather.thunder_strength = 1.0;
    weather.rain_strength = 1.0;
    weather.lightning_timer = 0.5;

    // Advance 1 second: lightning timer should trigger a strike
    let strike = weather.update(1.0, Vec3::new(10.0, 60.0, 10.0), |_x, _z| 64.0);
    assert!(strike.is_some());
    assert_eq!(weather.active_lightning.len(), 1);
    assert!(weather.lightning_flash > 0.8);
    assert!(weather.modulate_daylight(0.5) > 1.0); // Flash spikes daylight
}
