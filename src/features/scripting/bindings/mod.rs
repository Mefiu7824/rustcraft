//! Katalog funkcji hosta (`HostFn`), instalacja sandboxowego API (`events`, `commands`, `task`,
//! `players`, `worlds`, `regions`, `entities`, `store`, `server`, `rc`, `require`) oraz dyspozytor
//! wywołań z bezstosowej trampoliny `LuaVm`.

pub mod entities_f4;
pub mod events_cmd;
pub mod ui_items;
pub mod world_f4;
pub mod world_player;

use crate::features::server::api::OwnerId;
use crate::features::server::ServerCore;

use super::host::ScriptPlugin;
use super::lua::{ClosureId, LuaError, LuaValue, LuaVm, NativeFnId, TableId, ThreadId};
use super::scheduler::{ScriptScheduler, WaitCondition};
use super::store::ScriptStore;
use super::test_runner::{handle_test_fn, HeadlessTestState, TestHostOp};

pub use entities_f4::build_entity_handle;
pub use events_cmd::{apply_lua_event_mutations, event_kind_to_name, event_to_lua_table};
pub use world_f4::build_world_handle_by_id;
pub use world_player::{build_player_handle, build_world_handle};
pub(super) use world_player::{parse_block_value, parse_ivec3, parse_vec3};

/// Identyfikatory wszystkich funkcji hosta dostępnych dla skryptów Lua.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum HostFn {
    Require = 1,

    // server.*
    ServerLog = 10,
    ServerBroadcast = 11,
    ServerExecute = 12,
    ServerTick = 13,
    ServerSimTime = 14,
    ServerGetTime = 15,
    ServerSetTime = 16,
    ServerGetWeather = 17,
    ServerSetWeather = 18,
    ServerGetSpawn = 19,
    ServerSetSpawn = 20,

    // events.*
    EventsOn = 30,
    EventsOnce = 31,
    EventsOff = 32,
    EventsEmit = 33,

    // commands.*
    CommandsRegister = 40,
    CommandsUnregister = 41,

    // task.*
    TaskAfter = 50,
    TaskEvery = 51,
    TaskAfterTicks = 52,
    TaskCancel = 53,
    TaskSpawn = 54,
    TaskWait = 55,
    TaskWaitTicks = 56,
    TaskWaitEvent = 57,
    TaskWaitDialog = 58,

    // players.* & metody obiektu gracza
    PlayersAll = 60,
    PlayersGet = 61,
    PlayersByName = 62,
    PlayersCount = 63,
    PlayerSendMessage = 64,
    PlayerTeleport = 65,
    PlayerSetGamemode = 66,
    PlayerHeal = 67,
    PlayerDamage = 68,
    PlayerGive = 69,
    PlayerTake = 70,
    PlayerCountItem = 71,
    PlayerClearInventory = 72,
    PlayerSetFly = 73,
    PlayerSetGod = 74,
    PlayerKick = 75,
    PlayerGetTemp = 76,
    PlayerSetTemp = 77,
    PlayerSetTeam = 78,
    PlayerSetVelocity = 79,

    // ui.*
    UiSendTitle = 80,
    UiSendActionBar = 81,
    UiSidebarSet = 82,
    UiSidebarClear = 83,
    UiBossbarShow = 84,
    UiBossbarUpdate = 85,
    UiBossbarHide = 86,
    UiOpenGrid = 87,
    UiOpenDialog = 88,
    UiCloseModal = 89,

    // worlds.*
    WorldsGetBlock = 90,
    WorldsSetBlock = 91,
    WorldsFill = 92,
    WorldsSpawnParticles = 93,
    WorldsPlaySound = 94,

    // regions.*
    RegionsDefineBox = 100,
    RegionsDefineSphere = 101,
    RegionsRemove = 102,
    RegionsAt = 103,
    RegionsPlayersIn = 104,

    // entities.*
    EntitiesSpawnMob = 110,
    EntitiesSpawnItem = 111,
    EntitiesClearMobs = 112,
    EntitiesCountMobs = 113,

    // store.*
    StorePlayer = 120,
    StoreWorld = 121,
    StoreGet = 122,
    StoreSet = 123,
    StoreDelete = 124,

    // dodatkowe metody p:*
    PlayerSendTitle = 130,
    PlayerSendActionbar = 131,
    PlayerPlaySound = 132,

    // teams.*
    TeamsCreate = 140,
    TeamsDelete = 141,
    TeamsAdd = 142,
    TeamsRemove = 143,
    TeamsMembers = 144,
    TeamsGet = 145,

    // items.*
    ItemsCreate = 150,

    // F4: worlds.* & WorldHandle
    WorldsMain = 160,
    WorldsRether = 161,
    WorldsCreate = 162,
    WorldsCloneTemplate = 163,
    WorldsGet = 164,
    WorldsDestroy = 165,
    WorldsList = 166,
    WorldReplace = 167,
    WorldSetRule = 168,
    WorldGetRule = 169,
    WorldSetTime = 170,
    WorldLockTime = 171,
    WorldSaveSchematic = 172,
    WorldPasteSchematic = 173,
    WorldSnapshot = 174,
    WorldRestoreSnapshot = 175,
    WorldSetChestSlot = 176,
    WorldClearChest = 177,
    WorldStrikeLightning = 178,
    WorldExplode = 179,
    WorldRaycast = 180,

    // F4: entities.* / EntityHandle / HologramHandle
    EntitiesGet = 185,
    EntitiesByTag = 186,
    EntitiesSpawnHologram = 187,
    EntityPos = 188,
    EntityTeleport = 189,
    EntitySetName = 190,
    EntityHasTag = 191,
    EntityAddTag = 192,
    EntityRemoveTag = 193,
    EntityHealth = 194,
    EntitySetHealth = 195,
    EntityRemove = 196,
    HologramSetLines = 200,
    HologramMove = 201,
    HologramRemove = 202,

    // F5: Headless Test Runner (`test.*`, aktywne wyłącznie pod `--test-script`)
    TestSpawnBot = 210,
    TestRemoveBot = 211,
    TestTick = 212,
    TestCommand = 213,
    TestChat = 214,
    TestMoveBot = 215,
    TestBreakBlock = 216,
    TestPlaceBlock = 217,
    TestInteractMob = 218,
    TestClickModal = 219,
    TestCloseModal = 220,
    TestUseItem = 221,
    TestDrainMessages = 222,
    TestAssert = 223,
    TestAssertEq = 224,
}

impl HostFn {
    pub fn from_u16(raw: u16) -> Option<Self> {
        let f = match raw {
            1 => Self::Require,
            10 => Self::ServerLog,
            11 => Self::ServerBroadcast,
            12 => Self::ServerExecute,
            13 => Self::ServerTick,
            14 => Self::ServerSimTime,
            15 => Self::ServerGetTime,
            16 => Self::ServerSetTime,
            17 => Self::ServerGetWeather,
            18 => Self::ServerSetWeather,
            19 => Self::ServerGetSpawn,
            20 => Self::ServerSetSpawn,
            30 => Self::EventsOn,
            31 => Self::EventsOnce,
            32 => Self::EventsOff,
            33 => Self::EventsEmit,
            40 => Self::CommandsRegister,
            41 => Self::CommandsUnregister,
            50 => Self::TaskAfter,
            51 => Self::TaskEvery,
            52 => Self::TaskAfterTicks,
            53 => Self::TaskCancel,
            54 => Self::TaskSpawn,
            55 => Self::TaskWait,
            56 => Self::TaskWaitTicks,
            57 => Self::TaskWaitEvent,
            58 => Self::TaskWaitDialog,
            60 => Self::PlayersAll,
            61 => Self::PlayersGet,
            62 => Self::PlayersByName,
            63 => Self::PlayersCount,
            64 => Self::PlayerSendMessage,
            65 => Self::PlayerTeleport,
            66 => Self::PlayerSetGamemode,
            67 => Self::PlayerHeal,
            68 => Self::PlayerDamage,
            69 => Self::PlayerGive,
            70 => Self::PlayerTake,
            71 => Self::PlayerCountItem,
            72 => Self::PlayerClearInventory,
            73 => Self::PlayerSetFly,
            74 => Self::PlayerSetGod,
            75 => Self::PlayerKick,
            76 => Self::PlayerGetTemp,
            77 => Self::PlayerSetTemp,
            78 => Self::PlayerSetTeam,
            79 => Self::PlayerSetVelocity,
            80 => Self::UiSendTitle,
            81 => Self::UiSendActionBar,
            82 => Self::UiSidebarSet,
            83 => Self::UiSidebarClear,
            84 => Self::UiBossbarShow,
            85 => Self::UiBossbarUpdate,
            86 => Self::UiBossbarHide,
            87 => Self::UiOpenGrid,
            88 => Self::UiOpenDialog,
            89 => Self::UiCloseModal,
            90 => Self::WorldsGetBlock,
            91 => Self::WorldsSetBlock,
            92 => Self::WorldsFill,
            93 => Self::WorldsSpawnParticles,
            94 => Self::WorldsPlaySound,
            100 => Self::RegionsDefineBox,
            101 => Self::RegionsDefineSphere,
            102 => Self::RegionsRemove,
            103 => Self::RegionsAt,
            104 => Self::RegionsPlayersIn,
            110 => Self::EntitiesSpawnMob,
            111 => Self::EntitiesSpawnItem,
            112 => Self::EntitiesClearMobs,
            113 => Self::EntitiesCountMobs,
            120 => Self::StorePlayer,
            121 => Self::StoreWorld,
            122 => Self::StoreGet,
            123 => Self::StoreSet,
            124 => Self::StoreDelete,
            130 => Self::PlayerSendTitle,
            131 => Self::PlayerSendActionbar,
            132 => Self::PlayerPlaySound,
            140 => Self::TeamsCreate,
            141 => Self::TeamsDelete,
            142 => Self::TeamsAdd,
            143 => Self::TeamsRemove,
            144 => Self::TeamsMembers,
            145 => Self::TeamsGet,
            150 => Self::ItemsCreate,
            160 => Self::WorldsMain,
            161 => Self::WorldsRether,
            162 => Self::WorldsCreate,
            163 => Self::WorldsCloneTemplate,
            164 => Self::WorldsGet,
            165 => Self::WorldsDestroy,
            166 => Self::WorldsList,
            167 => Self::WorldReplace,
            168 => Self::WorldSetRule,
            169 => Self::WorldGetRule,
            170 => Self::WorldSetTime,
            171 => Self::WorldLockTime,
            172 => Self::WorldSaveSchematic,
            173 => Self::WorldPasteSchematic,
            174 => Self::WorldSnapshot,
            175 => Self::WorldRestoreSnapshot,
            176 => Self::WorldSetChestSlot,
            177 => Self::WorldClearChest,
            178 => Self::WorldStrikeLightning,
            179 => Self::WorldExplode,
            180 => Self::WorldRaycast,
            185 => Self::EntitiesGet,
            186 => Self::EntitiesByTag,
            187 => Self::EntitiesSpawnHologram,
            188 => Self::EntityPos,
            189 => Self::EntityTeleport,
            190 => Self::EntitySetName,
            191 => Self::EntityHasTag,
            192 => Self::EntityAddTag,
            193 => Self::EntityRemoveTag,
            194 => Self::EntityHealth,
            195 => Self::EntitySetHealth,
            196 => Self::EntityRemove,
            200 => Self::HologramSetLines,
            201 => Self::HologramMove,
            202 => Self::HologramRemove,
            210 => Self::TestSpawnBot,
            211 => Self::TestRemoveBot,
            212 => Self::TestTick,
            213 => Self::TestCommand,
            214 => Self::TestChat,
            215 => Self::TestMoveBot,
            216 => Self::TestBreakBlock,
            217 => Self::TestPlaceBlock,
            218 => Self::TestInteractMob,
            219 => Self::TestClickModal,
            220 => Self::TestCloseModal,
            221 => Self::TestUseItem,
            222 => Self::TestDrainMessages,
            223 => Self::TestAssert,
            224 => Self::TestAssertEq,
            _ => return None,
        };
        Some(f)
    }
}

/// Akcja zwracana z `dispatch_host_call` do trampoliny `ScriptHost`.
pub enum HostAction {
    Return(Vec<LuaValue>),
    ParkThread(WaitCondition),
    SpawnThread {
        child: ThreadId,
        return_val: Vec<LuaValue>,
    },
    WakeDialogWaiters {
        player_id: u32,
        modal_id: String,
        choice_id: Option<String>,
        return_val: Vec<LuaValue>,
    },
    RunModule {
        module_name: String,
        closure: ClosureId,
    },
    ReentrantEmitCustom {
        name: String,
        payload: String,
    },
    ReentrantExecuteCommand {
        sender_id: Option<u32>,
        line: String,
    },
    ReentrantDamagePlayer {
        victim_id: u32,
        attacker_id: u32,
        amount: f32,
        kx: f32,
        kz: f32,
    },
    ReentrantTestOp(TestHostOp),
}

/// Zachowane metatabele dla uchwytów obiektowych (`player:*`, `store:*`, `world:*`, `entity:*`, `hologram:*`).
#[derive(Clone, Copy, Debug)]
pub struct HostMetatables {
    pub player_mt: TableId,
    pub store_mt: TableId,
    pub world_mt: TableId,
    pub entity_mt: TableId,
    pub hologram_mt: TableId,
}

fn host_val(f: HostFn) -> LuaValue {
    LuaValue::NativeFn(NativeFnId::Host(f as u16))
}

/// Instaluje pełne sandboxowe API RustCraft w tabeli globalnej maszyny `vm`.
pub fn install_host_api(vm: &mut LuaVm) -> Result<HostMetatables, LuaError> {
    let g = vm.globals;
    vm.table_set_str(g, "require", host_val(HostFn::Require))?;

    // Metatabela gracza (`p:send_message(...)`, `p:teleport(...)`, itd.)
    let player_methods = vm.new_table()?;
    for &(name, f) in &[
        ("send_message", HostFn::PlayerSendMessage),
        ("teleport", HostFn::PlayerTeleport),
        ("set_gamemode", HostFn::PlayerSetGamemode),
        ("heal", HostFn::PlayerHeal),
        ("damage", HostFn::PlayerDamage),
        ("give", HostFn::PlayerGive),
        ("take", HostFn::PlayerTake),
        ("count_item", HostFn::PlayerCountItem),
        ("clear_inventory", HostFn::PlayerClearInventory),
        ("set_fly", HostFn::PlayerSetFly),
        ("set_god", HostFn::PlayerSetGod),
        ("kick", HostFn::PlayerKick),
        ("get_temp", HostFn::PlayerGetTemp),
        ("set_temp", HostFn::PlayerSetTemp),
        ("set_team", HostFn::PlayerSetTeam),
        ("set_velocity", HostFn::PlayerSetVelocity),
        ("send_title", HostFn::PlayerSendTitle),
        ("send_actionbar", HostFn::PlayerSendActionbar),
        ("play_sound", HostFn::PlayerPlaySound),
    ] {
        vm.table_set_str(player_methods, name, host_val(f))?;
    }
    let player_mt = vm.new_table()?;
    vm.table_set_str(player_mt, "__index", LuaValue::Table(player_methods))?;

    // Metatabela magazynu `store` (`bucket:get`, `bucket:set`, `bucket:delete`)
    let store_methods = vm.new_table()?;
    for &(name, f) in &[
        ("get", HostFn::StoreGet),
        ("set", HostFn::StoreSet),
        ("delete", HostFn::StoreDelete),
    ] {
        vm.table_set_str(store_methods, name, host_val(f))?;
    }
    let store_mt = vm.new_table()?;
    vm.table_set_str(store_mt, "__index", LuaValue::Table(store_methods))?;

    let server_tbl = build_module(
        vm,
        &[
            ("log", HostFn::ServerLog),
            ("broadcast", HostFn::ServerBroadcast),
            ("execute", HostFn::ServerExecute),
            ("tick", HostFn::ServerTick),
            ("sim_time", HostFn::ServerSimTime),
            ("get_time", HostFn::ServerGetTime),
            ("set_time", HostFn::ServerSetTime),
            ("get_weather", HostFn::ServerGetWeather),
            ("set_weather", HostFn::ServerSetWeather),
            ("get_spawn", HostFn::ServerGetSpawn),
            ("set_spawn", HostFn::ServerSetSpawn),
        ],
    )?;

    let events_tbl = build_module(
        vm,
        &[
            ("on", HostFn::EventsOn),
            ("once", HostFn::EventsOnce),
            ("off", HostFn::EventsOff),
            ("emit", HostFn::EventsEmit),
        ],
    )?;

    let commands_tbl = build_module(
        vm,
        &[
            ("register", HostFn::CommandsRegister),
            ("unregister", HostFn::CommandsUnregister),
        ],
    )?;

    let task_tbl = build_module(
        vm,
        &[
            ("after", HostFn::TaskAfter),
            ("every", HostFn::TaskEvery),
            ("after_ticks", HostFn::TaskAfterTicks),
            ("cancel", HostFn::TaskCancel),
            ("spawn", HostFn::TaskSpawn),
            ("wait", HostFn::TaskWait),
            ("wait_ticks", HostFn::TaskWaitTicks),
            ("wait_event", HostFn::TaskWaitEvent),
            ("wait_dialog", HostFn::TaskWaitDialog),
        ],
    )?;

    let players_tbl = build_module(
        vm,
        &[
            ("all", HostFn::PlayersAll),
            ("get", HostFn::PlayersGet),
            ("by_name", HostFn::PlayersByName),
            ("count", HostFn::PlayersCount),
        ],
    )?;

    let worlds_tbl = build_module(
        vm,
        &[
            ("main", HostFn::WorldsMain),
            ("rether", HostFn::WorldsRether),
            ("create", HostFn::WorldsCreate),
            ("clone_template", HostFn::WorldsCloneTemplate),
            ("get", HostFn::WorldsGet),
            ("destroy", HostFn::WorldsDestroy),
            ("list", HostFn::WorldsList),
            ("get_block", HostFn::WorldsGetBlock),
            ("set_block", HostFn::WorldsSetBlock),
            ("fill", HostFn::WorldsFill),
            ("replace", HostFn::WorldReplace),
            ("set_rule", HostFn::WorldSetRule),
            ("get_rule", HostFn::WorldGetRule),
            ("set_time", HostFn::WorldSetTime),
            ("lock_time", HostFn::WorldLockTime),
            ("save_schematic", HostFn::WorldSaveSchematic),
            ("paste_schematic", HostFn::WorldPasteSchematic),
            ("snapshot", HostFn::WorldSnapshot),
            ("restore_snapshot", HostFn::WorldRestoreSnapshot),
            ("set_chest_slot", HostFn::WorldSetChestSlot),
            ("clear_chest", HostFn::WorldClearChest),
            ("strike_lightning", HostFn::WorldStrikeLightning),
            ("explode", HostFn::WorldExplode),
            ("raycast", HostFn::WorldRaycast),
            ("spawn_particles", HostFn::WorldsSpawnParticles),
            ("play_sound", HostFn::WorldsPlaySound),
        ],
    )?;
    let world_mt = vm.new_table()?;
    vm.table_set_str(world_mt, "__index", LuaValue::Table(worlds_tbl))?;

    let ui_tbl = build_module(
        vm,
        &[
            ("send_title", HostFn::UiSendTitle),
            ("send_actionbar", HostFn::UiSendActionBar),
            ("sidebar_set", HostFn::UiSidebarSet),
            ("sidebar_clear", HostFn::UiSidebarClear),
            ("bossbar_show", HostFn::UiBossbarShow),
            ("bossbar_update", HostFn::UiBossbarUpdate),
            ("bossbar_hide", HostFn::UiBossbarHide),
            ("open_grid", HostFn::UiOpenGrid),
            ("open_dialog", HostFn::UiOpenDialog),
            ("close_modal", HostFn::UiCloseModal),
        ],
    )?;

    let teams_tbl = build_module(
        vm,
        &[
            ("create", HostFn::TeamsCreate),
            ("delete", HostFn::TeamsDelete),
            ("add", HostFn::TeamsAdd),
            ("remove", HostFn::TeamsRemove),
            ("members", HostFn::TeamsMembers),
            ("get", HostFn::TeamsGet),
        ],
    )?;

    let items_tbl = build_module(vm, &[("create", HostFn::ItemsCreate)])?;

    let regions_tbl = build_module(
        vm,
        &[
            ("define_box", HostFn::RegionsDefineBox),
            ("define_sphere", HostFn::RegionsDefineSphere),
            ("remove", HostFn::RegionsRemove),
            ("at", HostFn::RegionsAt),
            ("players_in", HostFn::RegionsPlayersIn),
        ],
    )?;

    let entities_tbl = build_module(
        vm,
        &[
            ("spawn_mob", HostFn::EntitiesSpawnMob),
            ("spawn_item", HostFn::EntitiesSpawnItem),
            ("clear_mobs", HostFn::EntitiesClearMobs),
            ("count_mobs", HostFn::EntitiesCountMobs),
            ("get", HostFn::EntitiesGet),
            ("by_tag", HostFn::EntitiesByTag),
            ("spawn_hologram", HostFn::EntitiesSpawnHologram),
        ],
    )?;

    let entity_methods = build_module(
        vm,
        &[
            ("pos", HostFn::EntityPos),
            ("teleport", HostFn::EntityTeleport),
            ("set_name", HostFn::EntitySetName),
            ("has_tag", HostFn::EntityHasTag),
            ("add_tag", HostFn::EntityAddTag),
            ("remove_tag", HostFn::EntityRemoveTag),
            ("health", HostFn::EntityHealth),
            ("set_health", HostFn::EntitySetHealth),
            ("remove", HostFn::EntityRemove),
        ],
    )?;
    let entity_mt = vm.new_table()?;
    vm.table_set_str(entity_mt, "__index", LuaValue::Table(entity_methods))?;

    let hologram_methods = build_module(
        vm,
        &[
            ("set_lines", HostFn::HologramSetLines),
            ("move", HostFn::HologramMove),
            ("remove", HostFn::HologramRemove),
        ],
    )?;
    let hologram_mt = vm.new_table()?;
    vm.table_set_str(hologram_mt, "__index", LuaValue::Table(hologram_methods))?;

    let store_tbl = build_module(
        vm,
        &[
            ("player", HostFn::StorePlayer),
            ("world", HostFn::StoreWorld),
        ],
    )?;
    let global_bucket = make_store_bucket(vm, store_mt, "global", "")?;
    vm.table_set_str(store_tbl, "global", LuaValue::Table(global_bucket))?;

    // Instalacja w `_G` oraz jako zbiorcza przestrzeń nazw `rc.*`
    let rc_tbl = vm.new_table()?;
    for &(name, tbl) in &[
        ("server", server_tbl),
        ("events", events_tbl),
        ("commands", commands_tbl),
        ("task", task_tbl),
        ("players", players_tbl),
        ("worlds", worlds_tbl),
        ("ui", ui_tbl),
        ("teams", teams_tbl),
        ("items", items_tbl),
        ("regions", regions_tbl),
        ("entities", entities_tbl),
        ("store", store_tbl),
    ] {
        vm.table_set_str(g, name, LuaValue::Table(tbl))?;
        vm.table_set_str(rc_tbl, name, LuaValue::Table(tbl))?;
    }
    vm.table_set_str(g, "rc", LuaValue::Table(rc_tbl))?;

    Ok(HostMetatables {
        player_mt,
        store_mt,
        world_mt,
        entity_mt,
        hologram_mt,
    })
}

/// Instaluje moduł `test.*` w globalnej przestrzeni VM — WYŁĄCZNIE dla headless `--test-script`.
pub fn install_test_api(vm: &mut LuaVm) -> Result<(), LuaError> {
    let g = vm.globals;
    let test_tbl = build_module(
        vm,
        &[
            ("spawn_bot", HostFn::TestSpawnBot),
            ("remove_bot", HostFn::TestRemoveBot),
            ("tick", HostFn::TestTick),
            ("command", HostFn::TestCommand),
            ("chat", HostFn::TestChat),
            ("move_bot", HostFn::TestMoveBot),
            ("break_block", HostFn::TestBreakBlock),
            ("place_block", HostFn::TestPlaceBlock),
            ("interact_mob", HostFn::TestInteractMob),
            ("click_modal", HostFn::TestClickModal),
            ("close_modal", HostFn::TestCloseModal),
            ("use_item", HostFn::TestUseItem),
            ("drain_messages", HostFn::TestDrainMessages),
            ("assert", HostFn::TestAssert),
            ("assert_eq", HostFn::TestAssertEq),
        ],
    )?;
    vm.table_set_str(g, "test", LuaValue::Table(test_tbl))?;
    Ok(())
}

fn build_module(vm: &mut LuaVm, fns: &[(&str, HostFn)]) -> Result<TableId, LuaError> {
    let tbl = vm.new_table()?;
    for &(name, f) in fns {
        vm.table_set_str(tbl, name, host_val(f))?;
    }
    Ok(tbl)
}

pub fn make_store_bucket(
    vm: &mut LuaVm,
    store_mt: TableId,
    scope: &str,
    target: &str,
) -> Result<TableId, LuaError> {
    let tbl = vm.new_table()?;
    vm.table_set_str(tbl, "__scope", LuaValue::Str(scope.to_string()))?;
    vm.table_set_str(tbl, "__target", LuaValue::Str(target.to_string()))?;
    vm.set_metatable(tbl, Some(store_mt))?;
    Ok(tbl)
}

/// Główny dyspozytor wywołań hosta z bezstosowej pętli `ScriptHost`.
#[allow(clippy::too_many_arguments)]
pub fn dispatch_host_call(
    core: &mut ServerCore,
    plugin: &mut ScriptPlugin,
    scheduler: &mut ScriptScheduler,
    store: &mut ScriptStore,
    test_state: Option<&mut HeadlessTestState>,
    owner: OwnerId,
    fn_id: u16,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    let func = HostFn::from_u16(fn_id)
        .ok_or_else(|| LuaError::InvalidApi(format!("unknown host function id {}", fn_id)))?;
    match func {
        HostFn::Require
        | HostFn::ServerLog
        | HostFn::ServerBroadcast
        | HostFn::ServerExecute
        | HostFn::ServerTick
        | HostFn::ServerSimTime
        | HostFn::ServerGetTime
        | HostFn::ServerSetTime
        | HostFn::ServerGetWeather
        | HostFn::ServerSetWeather
        | HostFn::ServerGetSpawn
        | HostFn::ServerSetSpawn
        | HostFn::EventsOn
        | HostFn::EventsOnce
        | HostFn::EventsOff
        | HostFn::EventsEmit
        | HostFn::CommandsRegister
        | HostFn::CommandsUnregister
        | HostFn::TaskAfter
        | HostFn::TaskEvery
        | HostFn::TaskAfterTicks
        | HostFn::TaskCancel
        | HostFn::TaskSpawn
        | HostFn::TaskWait
        | HostFn::TaskWaitTicks
        | HostFn::TaskWaitEvent
        | HostFn::StorePlayer
        | HostFn::StoreWorld
        | HostFn::StoreGet
        | HostFn::StoreSet
        | HostFn::StoreDelete => {
            events_cmd::handle_events_cmd_task(core, plugin, scheduler, store, owner, func, args)
        }
        HostFn::UiSendTitle
        | HostFn::UiSendActionBar
        | HostFn::UiSidebarSet
        | HostFn::UiSidebarClear
        | HostFn::UiBossbarShow
        | HostFn::UiBossbarUpdate
        | HostFn::UiBossbarHide
        | HostFn::UiOpenGrid
        | HostFn::UiOpenDialog
        | HostFn::UiCloseModal
        | HostFn::TaskWaitDialog
        | HostFn::TeamsCreate
        | HostFn::TeamsDelete
        | HostFn::TeamsAdd
        | HostFn::TeamsRemove
        | HostFn::TeamsMembers
        | HostFn::TeamsGet
        | HostFn::ItemsCreate
        | HostFn::PlayerSetTeam
        | HostFn::PlayerSetVelocity
        | HostFn::PlayerSendTitle
        | HostFn::PlayerSendActionbar
        | HostFn::PlayerPlaySound
        | HostFn::WorldsSpawnParticles
        | HostFn::WorldsPlaySound => {
            ui_items::handle_ui_teams_items(core, plugin, owner, func, args)
        }
        HostFn::WorldsMain
        | HostFn::WorldsRether
        | HostFn::WorldsCreate
        | HostFn::WorldsCloneTemplate
        | HostFn::WorldsGet
        | HostFn::WorldsDestroy
        | HostFn::WorldsList
        | HostFn::WorldReplace
        | HostFn::WorldSetRule
        | HostFn::WorldGetRule
        | HostFn::WorldSetTime
        | HostFn::WorldLockTime
        | HostFn::WorldSaveSchematic
        | HostFn::WorldPasteSchematic
        | HostFn::WorldSnapshot
        | HostFn::WorldRestoreSnapshot
        | HostFn::WorldSetChestSlot
        | HostFn::WorldClearChest
        | HostFn::WorldStrikeLightning
        | HostFn::WorldExplode
        | HostFn::WorldRaycast => world_f4::handle_world_f4(core, plugin, owner, func, args),
        HostFn::EntitiesSpawnMob
        | HostFn::EntitiesGet
        | HostFn::EntitiesByTag
        | HostFn::EntitiesSpawnHologram
        | HostFn::EntityPos
        | HostFn::EntityTeleport
        | HostFn::EntitySetName
        | HostFn::EntityHasTag
        | HostFn::EntityAddTag
        | HostFn::EntityRemoveTag
        | HostFn::EntityHealth
        | HostFn::EntitySetHealth
        | HostFn::EntityRemove
        | HostFn::HologramSetLines
        | HostFn::HologramMove
        | HostFn::HologramRemove => entities_f4::handle_entities_f4(core, plugin, owner, func, args),
        HostFn::TestSpawnBot
        | HostFn::TestRemoveBot
        | HostFn::TestTick
        | HostFn::TestCommand
        | HostFn::TestChat
        | HostFn::TestMoveBot
        | HostFn::TestBreakBlock
        | HostFn::TestPlaceBlock
        | HostFn::TestInteractMob
        | HostFn::TestClickModal
        | HostFn::TestCloseModal
        | HostFn::TestUseItem
        | HostFn::TestDrainMessages
        | HostFn::TestAssert
        | HostFn::TestAssertEq => handle_test_fn(plugin, test_state, func, args),
        _ => world_player::handle_world_player_region_entity(core, plugin, owner, func, args),
    }
}
