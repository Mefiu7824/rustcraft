//! Struktury danych i snapshoty przesyłane przez binarny protokół sieciowy v5.

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerInfo {
    pub id: u32,
    pub nickname: String,
    pub ping_ms: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerPosUpdate {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub is_sneaking: bool,
    pub is_sprinting: bool,
    pub dimension: u8,
    pub is_dead: bool,
}

pub const MOB_FLAG_NO_AI: u8 = 1 << 0;
pub const MOB_FLAG_INVULNERABLE: u8 = 1 << 1;
pub const MOB_FLAG_NAME_VISIBLE: u8 = 1 << 2;
pub const MOB_FLAG_SILENT: u8 = 1 << 3;
pub const MOB_FLAG_PERSISTENT: u8 = 1 << 4;
pub const MOB_FLAG_HUMANOID_NPC: u8 = 1 << 5;

#[derive(Clone, Debug, PartialEq)]
pub struct MobSyncEntry {
    pub id: u32,
    pub kind: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub health: f32,
    pub is_dead: bool,
    pub walk_phase: f32,
    pub is_baby: bool,
    pub wool_color: u8,
    pub is_sheared: bool,
    pub is_puffed: bool,
    pub fuse: f32,
    pub is_ignited: bool,
    pub dimension: u8,
    pub custom_name: Option<String>,
    pub flags: u8,
    pub skin_hash: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerItemStack {
    pub block: u8,
    pub count: u8,
    pub durability: u16,
    pub meta_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventorySnapshot {
    pub selected_hotbar_slot: u8,
    pub hotbar: [Option<PlayerItemStack>; 10],
    pub main: [Option<PlayerItemStack>; 27],
    pub armor: [Option<PlayerItemStack>; 4],
    pub offhand: Option<PlayerItemStack>,
    pub cursor: Option<PlayerItemStack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerData {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub health: f32,
    pub max_health: f32,
    pub hunger: f32,
    pub max_hunger: f32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub air: f32,
    pub selected_hotbar_slot: u8,
    pub hotbar: [Option<PlayerItemStack>; 10],
    pub main: [Option<PlayerItemStack>; 27],
    pub armor: [Option<PlayerItemStack>; 4],
    pub offhand: Option<PlayerItemStack>,
    pub spawn_point: Option<(i32, i32, i32)>,
    // DLACZEGO: Pola dimension i gamemode muszą być na końcu, aby zachować prefiks formatu v4 dla migracji.
    pub dimension: u8,
    pub gamemode: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldItemEntry {
    pub id: u32,
    pub dimension: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub velocity_x: f32,
    pub velocity_y: f32,
    pub velocity_z: f32,
    pub block: u8,
    pub count: u8,
    pub pickup_delay: f32,
    pub age: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChestSnapshot {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub items: [Option<PlayerItemStack>; 27],
}

#[derive(Clone, Debug, PartialEq)]
pub struct FurnaceSnapshot {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub input: Option<PlayerItemStack>,
    pub fuel: Option<PlayerItemStack>,
    pub output: Option<PlayerItemStack>,
    pub burn_time_remaining: f32,
    pub burn_time_total: f32,
    pub cook_progress: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimedTntEntry {
    pub dimension: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub velocity_x: f32,
    pub velocity_y: f32,
    pub velocity_z: f32,
    pub fuse: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrowEntry {
    pub id: u32,
    pub dimension: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub velocity_x: f32,
    pub velocity_y: f32,
    pub velocity_z: f32,
    pub shooter_is_player: bool,
    pub in_ground: bool,
    pub lifetime: f32,
    pub damage: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningEntry {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub timer: f32,
    pub max_duration: f32,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeatherSnapshot {
    pub current_type: u8,
    pub timer: f32,
    pub rain_strength: f32,
    pub thunder_strength: f32,
    pub lightning_timer: f32,
    pub lightning_flash: f32,
    pub rng_state: u64,
    pub active_lightning: Vec<LightningEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorldSnapshot {
    pub items: Vec<WorldItemEntry>,
    pub chests: Vec<ChestSnapshot>,
    pub furnaces: Vec<FurnaceSnapshot>,
    pub primed_tnts: Vec<PrimedTntEntry>,
    pub arrows: Vec<ArrowEntry>,
    pub weather: WeatherSnapshot,
}

impl Default for WorldSnapshot {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            chests: Vec::new(),
            furnaces: Vec::new(),
            primed_tnts: Vec::new(),
            arrows: Vec::new(),
            weather: WeatherSnapshot {
                current_type: 0,
                timer: 900.0,
                rain_strength: 0.0,
                thunder_strength: 0.0,
                lightning_timer: 8.0,
                lightning_flash: 0.0,
                rng_state: 0,
                active_lightning: Vec::new(),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModSyncEntry {
    pub mod_id: String,
    pub content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortalFrameEntry {
    pub dimension: u8,
    pub origin_x: i32,
    pub origin_y: i32,
    pub origin_z: i32,
    pub width: i32,
    pub height: i32,
    pub axis: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortalLinkEntry {
    pub id: u32,
    pub overworld: PortalFrameEntry,
    pub rether: PortalFrameEntry,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HudOverlayOp {
    ShowTitle {
        title: String,
        subtitle: String,
        fade_in: f32,
        stay: f32,
        fade_out: f32,
    },
    ActionBar {
        text: String,
        duration: f32,
    },
    SetSidebar {
        title: String,
        lines: Vec<String>,
    },
    ClearSidebar,
    UpsertBossBar {
        bar_id: String,
        title: String,
        progress: f32,
        color: [u8; 3],
    },
    RemoveBossBar {
        bar_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptModalGridItem {
    pub slot: u16,
    pub item: PlayerItemStack,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptModalChoice {
    pub choice_id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptModalKind {
    Grid {
        rows: u8,
        items: Vec<ScriptModalGridItem>,
    },
    Dialog {
        speaker: String,
        portrait_skin: String,
        text: String,
        choices: Vec<ScriptModalChoice>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ItemMetaEntry {
    pub meta_id: u32,
    pub name: String,
    pub lore: Vec<String>,
    pub tag: String,
    pub glint: bool,
    pub unbreakable: bool,
    pub color: Option<[u8; 3]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamEntry {
    pub id: String,
    pub prefix: String,
    pub color: [u8; 3],
    pub friendly_fire: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamMemberEntry {
    pub player_id: u32,
    pub team_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HologramEntry {
    pub id: u32,
    pub dimension: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HologramOp {
    Upsert(HologramEntry),
    Remove { id: u32 },
    Clear,
}
