//! Funkcje pomocnicze parsowania argumentów komend serwera (czas, moby, współrzędne, tekst pomocy).

use crate::features::entities::MobKind;

use super::permissions::PermissionLevel;

pub fn parse_time_value(value: &str) -> Option<f32> {
    match value.to_ascii_lowercase().as_str() {
        "day" | "1000" => Some(120.0),
        "noon" | "6000" => Some(240.0),
        "night" | "13000" => Some(360.0),
        "midnight" | "18000" => Some(0.0),
        ticks => {
            let ticks = ticks.parse::<f32>().ok()?;
            ticks
                .is_finite()
                .then(|| ticks.rem_euclid(24_000.0) / 24_000.0 * 480.0)
        }
    }
}

pub fn parse_mob_kind(name: &str) -> Option<MobKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "pig" | "swinia" => Some(MobKind::Pig),
        "cow" | "krowa" => Some(MobKind::Cow),
        "chicken" | "kurczak" => Some(MobKind::Chicken),
        "sheep" | "owca" => Some(MobKind::Sheep),
        "zombie" | "zombi" => Some(MobKind::Zombie),
        "skeleton" | "szkielet" => Some(MobKind::Skeleton),
        "reaper" => Some(MobKind::Reaper),
        "dolphin" | "delfin" => Some(MobKind::Dolphin),
        "cod" | "dorsz" => Some(MobKind::Cod),
        "salmon" | "losos" => Some(MobKind::Salmon),
        "pufferfish" | "rozdymka" => Some(MobKind::Pufferfish),
        "tropical_fish" | "tropikalna_ryba" => Some(MobKind::TropicalFish),
        "villager" | "osadnik" | "wiesniak" => Some(MobKind::Villager),
        "spider" | "pajak" => Some(MobKind::Spider),
        "iron_golem" | "golem" => Some(MobKind::IronGolem),
        _ => None,
    }
}

pub fn parse_coord(token: &str, current: f32) -> Option<f32> {
    let val = if let Some(rel) = token.strip_prefix('~') {
        if rel.is_empty() {
            current
        } else {
            current + rel.parse::<f32>().ok()?
        }
    } else {
        token.parse::<f32>().ok()?
    };
    val.is_finite().then_some(val)
}

pub fn format_help_lines(level: PermissionLevel, allow_spawn: bool) -> Vec<String> {
    let mut lines = vec![
        "Commands: /help, /list, /tell <player> <msg>, /tps, /time query, /weather query, /perms".to_string(),
    ];
    if allow_spawn {
        lines.push("Player teleport: /spawn".to_string());
    }
    if level >= PermissionLevel::Moderator {
        lines.push("Moderator (1+): /kick <player> [reason], /perms <player>".to_string());
    }
    if level >= PermissionLevel::GameMaster {
        lines.push("GameMaster (2+): /gamemode <survival|creative> [player], /fly [player] [on|off], /give [player] <item> [count], /tp, /time set, /weather, /heal, /kill, /clear, /effect, /spawnmob <kind> [count], /seed".to_string());
    }
    if level >= PermissionLevel::Admin {
        lines.push("Admin (3+): /op <player> [level], /deop <player>, /say <msg>, /status, /save-all".to_string());
    }
    if level >= PermissionLevel::Owner {
        lines.push("Owner (4): /stop".to_string());
    }
    lines
}
