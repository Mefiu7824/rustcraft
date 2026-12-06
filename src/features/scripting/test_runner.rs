//! Headless test runner dla skryptów Lua (`rustcraft-server --test-script <ścieżka>`).
//! Uruchamia `ServerCore` w trybie pamięciowym (`WorldPersistence::Memory`), wstrzykuje moduł `test.*`
//! (boty, ticki, akcje gracza, asercje) i zwraca ustrukturyzowany raport dla CI.

use std::collections::HashMap;
use std::path::Path;

use crate::core::math::{IVec3, Vec3};
use crate::features::net::protocol::{ClientPacket, ServerPacket};
use crate::features::server::api::OwnerId;
use crate::features::server::{
    OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, ServerWorld,
    WorldPersistence,
};
use crate::features::world::WorldGeneratorType;

use super::bindings::{build_player_handle, parse_block_value, parse_ivec3, parse_vec3, HostAction, HostFn};
use super::host::{ScriptHost, ScriptPlugin};
use super::lua::{LuaError, LuaValue, LuaVm};
use super::manifest::{load_package_from_dir, ScriptKind, ScriptPackage};

const MAX_TICKS_PER_CALL: u32 = 2_000;

/// Stan współdzielony w trybie `--test-script` (obecny na `ScriptHost` WYŁĄCZNIE w test runnerze).
#[derive(Clone, Debug)]
pub struct HeadlessTestState {
    pub next_bot_id: u32,
    pub assertions: u32,
    pub ticks_simulated: u64,
    pub bot_messages: HashMap<u32, Vec<String>>,
    pub console_logs: Vec<String>,
}

impl Default for HeadlessTestState {
    fn default() -> Self {
        Self {
            next_bot_id: 1000,
            assertions: 0,
            ticks_simulated: 0,
            bot_messages: HashMap::new(),
            console_logs: Vec::new(),
        }
    }
}

/// Operacje testowe wymagające zamontowania `core.scripts` (re-entrancyjne wywołania `ServerCore`).
#[derive(Clone, Debug)]
pub enum TestHostOp {
    SpawnBot {
        name: String,
        gamemode: Option<u8>,
        pos: Option<Vec3>,
        is_op: bool,
    },
    RemoveBot {
        player_id: u32,
    },
    Tick {
        count: u32,
    },
    Command {
        sender_id: Option<u32>,
        line: String,
    },
    Chat {
        player_id: u32,
        text: String,
    },
    MoveBot {
        player_id: u32,
        pos: Vec3,
    },
    BreakBlock {
        player_id: u32,
        pos: IVec3,
    },
    PlaceBlock {
        player_id: u32,
        pos: IVec3,
        block: u8,
    },
    InteractMob {
        player_id: u32,
        mob_id: u32,
    },
    ClickModal {
        player_id: u32,
        index: u16,
        button: u8,
    },
    CloseModal {
        player_id: u32,
    },
    UseItem {
        player_id: u32,
        target_block: Option<(i32, i32, i32)>,
    },
    DrainMessages {
        player_id: u32,
    },
}

/// Wynik uruchomienia skryptu testowego w trybie headless.
#[derive(Clone, Debug)]
pub struct TestRunReport {
    pub passed: bool,
    pub assertions: u32,
    pub ticks_simulated: u64,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

/// Uruchamia plik `.lua` jako test integracyjny z opcjonalnymi katalogami pluginów/trybu gry.
pub fn run_headless_test_script(
    script_path: &Path,
    plugin_dirs: &[&Path],
    gamemode_dir: Option<&Path>,
) -> TestRunReport {
    let source = match std::fs::read_to_string(script_path) {
        Ok(s) => s,
        Err(e) => {
            return TestRunReport {
                passed: false,
                assertions: 0,
                ticks_simulated: 0,
                logs: Vec::new(),
                error: Some(format!("Failed to read test script {}: {e}", script_path.display())),
            };
        }
    };

    let mut extra_packages = Vec::new();
    if let Some(gm) = gamemode_dir {
        match load_package_from_dir(gm, ScriptKind::Gamemode) {
            Ok(pkg) => extra_packages.push(pkg),
            Err(e) => {
                return TestRunReport {
                    passed: false,
                    assertions: 0,
                    ticks_simulated: 0,
                    logs: Vec::new(),
                    error: Some(format!("Failed to load gamemode {}: {e}", gm.display())),
                };
            }
        }
    }
    for dir in plugin_dirs {
        match load_package_from_dir(dir, ScriptKind::Plugin) {
            Ok(pkg) => extra_packages.push(pkg),
            Err(e) => {
                return TestRunReport {
                    passed: false,
                    assertions: 0,
                    ticks_simulated: 0,
                    logs: Vec::new(),
                    error: Some(format!("Failed to load plugin {}: {e}", dir.display())),
                };
            }
        }
    }

    let name = script_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("headless_test");
    run_headless_test_source(name, &source, extra_packages)
}

/// Uruchamia kod źródłowy testu Lua w świeżym, pamięciowym `ServerCore` (przydatne w CI i testach Rust).
pub fn run_headless_test_source(
    test_name: &str,
    source: &str,
    extra_packages: Vec<ScriptPackage>,
) -> TestRunReport {
    let mut cfg = ServerCoreConfig::default();
    cfg.level_seed = 1337;
    cfg.spawn_pos = (8.5, 5.0, 8.5);
    cfg.spawn_protection = 0;
    cfg.spawn_mobs = false;
    cfg.pvp = true;

    let mut core = ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    );
    core.world = ServerWorld::new(1337, WorldGeneratorType::Superflat, WorldPersistence::Memory);
    core.world.pregenerate_spawn(core.config.spawn_pos, 1);
    if let Some(host) = core.scripts.as_mut() {
        host.test_state = Some(HeadlessTestState::default());
    }

    for pkg in extra_packages {
        if let Some(src_dir) = pkg.source_dir.as_ref() {
            let schem_dir = src_dir.join("schematics");
            if schem_dir.is_dir() {
                core.worlds.add_schematic_dir(schem_dir);
            }
        }
        if let Err(err) = core.load_script_package(pkg) {
            return TestRunReport {
                passed: false,
                assertions: 0,
                ticks_simulated: 0,
                logs: Vec::new(),
                error: Some(format!("Failed to initialize dependency package: {err}")),
            };
        }
    }

    let clean_id: String = test_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(48)
        .collect();
    let test_id = if clean_id.is_empty() {
        "headless_test".to_string()
    } else {
        format!("test_{clean_id}")
    };
    let test_pkg = ScriptPackage::from_inline(test_id, ScriptKind::Gamemode, source);
    let load_res = core.load_script_package(test_pkg);

    let drained = core.drain_outgoing();
    if let Some(host) = core.scripts.as_mut() {
        capture_outgoing_messages(&core.players, drained, host);
    }

    let (assertions, ticks_simulated, logs) = core
        .scripts
        .as_ref()
        .and_then(|h| h.test_state.as_ref())
        .map(|st| (st.assertions, st.ticks_simulated, st.console_logs.clone()))
        .unwrap_or_default();

    match load_res {
        Ok(_) => TestRunReport {
            passed: true,
            assertions,
            ticks_simulated,
            logs,
            error: None,
        },
        Err(err) => TestRunReport {
            passed: false,
            assertions,
            ticks_simulated,
            logs,
            error: Some(err),
        },
    }
}

/// Przechwytuje zdarzenia `ServerOutgoing` podczas operacji testowych (wiadomości czatu botów i logi konsoli).
pub(super) fn capture_outgoing_messages(
    players: &HashMap<u32, crate::features::server::ServerPlayer>,
    outgoing: Vec<ServerOutgoing>,
    host: &mut ScriptHost,
) {
    let Some(st) = host.test_state.as_mut() else {
        return;
    };
    for ev in outgoing {
        match ev {
            ServerOutgoing::ConsoleLog(msg) => st.console_logs.push(msg),
            ServerOutgoing::ToPlayer(pid, ServerPacket::ChatMessage { sender, text, is_system }) => {
                let line = if is_system || sender.is_empty() {
                    text
                } else {
                    format!("<{sender}> {text}")
                };
                st.bot_messages.entry(pid).or_default().push(line);
            }
            ServerOutgoing::Broadcast(ServerPacket::ChatMessage { sender, text, is_system }) => {
                let line = if is_system || sender.is_empty() {
                    text
                } else {
                    format!("<{sender}> {text}")
                };
                for &pid in players.keys() {
                    st.bot_messages.entry(pid).or_default().push(line.clone());
                }
            }
            _ => {}
        }
    }
}

/// Parsuje wywołanie funkcji `test.*` w `dispatch_host_call`.
pub(super) fn handle_test_fn(
    plugin: &mut ScriptPlugin,
    test_state: Option<&mut HeadlessTestState>,
    func: HostFn,
    args: Vec<LuaValue>,
) -> Result<HostAction, LuaError> {
    let Some(st) = test_state else {
        return Err(LuaError::InvalidApi(
            "test.* API is only available in headless --test-script mode".to_string(),
        ));
    };
    let vm = &plugin.vm;
    match func {
        HostFn::TestSpawnBot => {
            let name = args
                .first()
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Bot{}", st.next_bot_id));
            let mut gamemode: Option<u8> = None;
            let mut pos = None;
            let mut is_op = false;
            if let Some(tbl) = args.get(1).and_then(|v| v.as_table()).and_then(|id| vm.get_table(id)) {
                match tbl.get_str("gamemode") {
                    LuaValue::Str(s) => {
                        gamemode = Some(match s.trim().to_ascii_lowercase().as_str() {
                            "creative" | "c" => 1,
                            "adventure" | "a" => 2,
                            "spectator" | "sp" => 3,
                            _ => 0,
                        });
                    }
                    LuaValue::Int(n) => gamemode = Some(n.clamp(0, 3) as u8),
                    _ => {}
                }
                let pos_val = tbl.get_str("pos");
                if !matches!(pos_val, LuaValue::Nil) {
                    if let Ok(p) = parse_vec3(vm, Some(&pos_val)) {
                        pos = Some(p);
                    }
                }
                is_op = tbl.get_str("op").is_truthy();
            }
            Ok(HostAction::ReentrantTestOp(TestHostOp::SpawnBot {
                name,
                gamemode,
                pos,
                is_op,
            }))
        }
        HostFn::TestRemoveBot => {
            let pid = extract_bot_id(vm, args.first())?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::RemoveBot { player_id: pid }))
        }
        HostFn::TestTick => {
            let count = args
                .first()
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                .clamp(1, MAX_TICKS_PER_CALL as i64) as u32;
            Ok(HostAction::ReentrantTestOp(TestHostOp::Tick { count }))
        }
        HostFn::TestCommand => {
            let (sender_id, line_arg) = match args.first() {
                None | Some(LuaValue::Nil) => (None, args.get(1)),
                Some(LuaValue::Str(_)) if args.len() == 1 => (None, args.first()),
                other => (Some(extract_bot_id(vm, other)?), args.get(1)),
            };
            let line = line_arg
                .and_then(|v| v.as_str())
                .ok_or_else(|| LuaError::InvalidApi("test.command expects command string".to_string()))?
                .to_string();
            Ok(HostAction::ReentrantTestOp(TestHostOp::Command { sender_id, line }))
        }
        HostFn::TestChat => {
            let pid = extract_bot_id(vm, args.first())?;
            let text = args
                .get(1)
                .map(|v| v.to_lua_string())
                .unwrap_or_default();
            Ok(HostAction::ReentrantTestOp(TestHostOp::Chat { player_id: pid, text }))
        }
        HostFn::TestMoveBot => {
            let pid = extract_bot_id(vm, args.first())?;
            let pos = parse_vec3(vm, args.get(1))?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::MoveBot { player_id: pid, pos }))
        }
        HostFn::TestBreakBlock => {
            let pid = extract_bot_id(vm, args.first())?;
            let pos = parse_ivec3(vm, args.get(1))?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::BreakBlock { player_id: pid, pos }))
        }
        HostFn::TestPlaceBlock => {
            let pid = extract_bot_id(vm, args.first())?;
            let pos = parse_ivec3(vm, args.get(1))?;
            let blk = parse_block_value(args.get(2))
                .ok_or_else(|| LuaError::InvalidApi("test.place_block unknown block".to_string()))?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::PlaceBlock {
                player_id: pid,
                pos,
                block: blk.to_u8(),
            }))
        }
        HostFn::TestInteractMob => {
            let pid = extract_bot_id(vm, args.first())?;
            let mob_id = extract_bot_id(vm, args.get(1))?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::InteractMob {
                player_id: pid,
                mob_id,
            }))
        }
        HostFn::TestClickModal => {
            let pid = extract_bot_id(vm, args.first())?;
            let index = args.get(1).and_then(|v| v.as_i64()).unwrap_or(0).max(0) as u16;
            let button = args.get(2).and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 2) as u8;
            Ok(HostAction::ReentrantTestOp(TestHostOp::ClickModal {
                player_id: pid,
                index,
                button,
            }))
        }
        HostFn::TestCloseModal => {
            let pid = extract_bot_id(vm, args.first())?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::CloseModal { player_id: pid }))
        }
        HostFn::TestUseItem => {
            let pid = extract_bot_id(vm, args.first())?;
            let target_block = match args.get(1) {
                None | Some(LuaValue::Nil) => None,
                other => {
                    let p = parse_ivec3(vm, other)?;
                    Some((p.x, p.y, p.z))
                }
            };
            Ok(HostAction::ReentrantTestOp(TestHostOp::UseItem {
                player_id: pid,
                target_block,
            }))
        }
        HostFn::TestDrainMessages => {
            let pid = extract_bot_id(vm, args.first())?;
            Ok(HostAction::ReentrantTestOp(TestHostOp::DrainMessages { player_id: pid }))
        }
        HostFn::TestAssert => {
            let cond = args.first().map(|v| v.is_truthy()).unwrap_or(false);
            if cond {
                st.assertions = st.assertions.saturating_add(1);
                Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
            } else {
                let msg = args
                    .get(1)
                    .map(|v| v.to_lua_string())
                    .unwrap_or_else(|| "assertion failed".to_string());
                Err(LuaError::Runtime(format!("test.assert failed: {msg}")))
            }
        }
        HostFn::TestAssertEq => {
            let actual = args.first().cloned().unwrap_or(LuaValue::Nil);
            let expected = args.get(1).cloned().unwrap_or(LuaValue::Nil);
            if lua_values_equal(&actual, &expected) {
                st.assertions = st.assertions.saturating_add(1);
                Ok(HostAction::Return(vec![LuaValue::Bool(true)]))
            } else {
                let msg = args
                    .get(2)
                    .map(|v| format!(" ({})", v.to_lua_string()))
                    .unwrap_or_default();
                Err(LuaError::Runtime(format!(
                    "test.assert_eq failed{msg}: expected {}, got {}",
                    expected.to_lua_string(),
                    actual.to_lua_string()
                )))
            }
        }
        _ => unreachable!(),
    }
}

/// Wykonuje re-entrancyjną operację `TestHostOp` na `ServerCore` z zamontowanym `ScriptHost`.
pub(super) fn execute_test_op(
    core: &mut ServerCore,
    mut host: Box<ScriptHost>,
    owner: OwnerId,
    op: TestHostOp,
) -> (Box<ScriptHost>, Result<Vec<LuaValue>, LuaError>) {
    match op {
        TestHostOp::SpawnBot {
            name,
            gamemode,
            pos,
            is_op,
        } => {
            let bot_id = {
                let Some(st) = host.test_state.as_mut() else {
                    return (host, Err(LuaError::InvalidApi("test mode inactive".to_string())));
                };
                let id = st.next_bot_id;
                st.next_bot_id = id.wrapping_add(1).max(1000);
                id
            };
            if is_op {
                core.ops.grant_op(&name, Some(PermissionLevel::Owner));
            }
            core.scripts = Some(host);
            core.on_player_join(bot_id, name, None, false, false, true, &[]);
            if let Some(gm) = gamemode {
                if let Some(p) = core.players.get_mut(&bot_id) {
                    p.gamemode = gm;
                }
            }
            if let Some(target) = pos {
                let wid = core.players.get(&bot_id).map_or(0, |p| p.world_id);
                let _ = core.teleport_player_to_world(bot_id, wid, target, None, None);
            }
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            let val = if let Some(idx) = host.find_idx_by_owner(owner) {
                let mt = host.plugins[idx].metatables.player_mt;
                build_player_handle(&mut host.plugins[idx].vm, core, mt, bot_id)
            } else {
                Ok(LuaValue::Nil)
            };
            (host, val.map(|v| vec![v]))
        }
        TestHostOp::RemoveBot { player_id } => {
            core.scripts = Some(host);
            let removed = core.remove_player(player_id).is_some();
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(removed)]))
        }
        TestHostOp::Tick { count } => {
            core.scripts = Some(host);
            for _ in 0..count {
                core.tick(0.05);
            }
            host = core.scripts.take().expect("script host must stay mounted");
            if let Some(st) = host.test_state.as_mut() {
                st.ticks_simulated = st.ticks_simulated.saturating_add(count as u64);
            }
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Int(core.api.tick_counter as i64)]))
        }
        TestHostOp::Command { sender_id, line } => {
            core.scripts = Some(host);
            core.execute_command(sender_id, &line);
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::Chat { player_id, text } => {
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::ChatMessage { text },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::MoveBot { player_id, pos } => {
            let (dim, yaw, pitch, tp_id) = core
                .players
                .get(&player_id)
                .map(|p| (p.dimension, p.yaw, p.pitch, p.pending_teleport_id.unwrap_or(0)))
                .unwrap_or((0, 0.0, 0.0, 0));
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::PlayerMove {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    yaw,
                    pitch,
                    is_sneaking: false,
                    is_sprinting: false,
                    is_blocking: false,
                    dimension: dim,
                    last_teleport_id: tp_id,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::BreakBlock { player_id, pos } => {
            let dim = core.players.get(&player_id).map_or(0, |p| p.dimension);
            let sim_time = core.sim_time;
            if let Some(p) = core.players.get_mut(&player_id) {
                p.mining_state = Some((
                    crate::features::world::DimensionId::from_u8(dim),
                    pos,
                    sim_time - 60.0,
                ));
            }
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::BlockChange {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    block: 0,
                    dimension: dim,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::PlaceBlock {
            player_id,
            pos,
            block,
        } => {
            let dim = core.players.get(&player_id).map_or(0, |p| p.dimension);
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::BlockChange {
                    x: pos.x,
                    y: pos.y,
                    z: pos.z,
                    block,
                    dimension: dim,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::InteractMob { player_id, mob_id } => {
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::InteractMob { mob_id },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::ClickModal {
            player_id,
            index,
            button,
        } => {
            let Some(modal_id) = core
                .api
                .ui
                .get_modal(player_id)
                .map(|m| m.modal_id.clone())
            else {
                return (host, Ok(vec![LuaValue::Bool(false)]));
            };
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::ScriptModalAction {
                    modal_id,
                    action_kind: 0,
                    index,
                    button,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::CloseModal { player_id } => {
            let Some(modal_id) = core
                .api
                .ui
                .get_modal(player_id)
                .map(|m| m.modal_id.clone())
            else {
                return (host, Ok(vec![LuaValue::Bool(false)]));
            };
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::ScriptModalAction {
                    modal_id,
                    action_kind: 1,
                    index: 0,
                    button: 0,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::UseItem {
            player_id,
            target_block,
        } => {
            let dim = core.players.get(&player_id).map_or(0, |p| p.dimension);
            core.scripts = Some(host);
            let _ = core.handle_client_packet(
                player_id,
                ClientPacket::UseHeldItem {
                    dimension: dim,
                    target_block,
                },
                None,
                true,
            );
            host = core.scripts.take().expect("script host must stay mounted");
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            (host, Ok(vec![LuaValue::Bool(true)]))
        }
        TestHostOp::DrainMessages { player_id } => {
            let drained = core.drain_outgoing();
            capture_outgoing_messages(&core.players, drained, &mut host);
            let msgs = host
                .test_state
                .as_mut()
                .and_then(|st| st.bot_messages.remove(&player_id))
                .unwrap_or_default();
            let val = if let Some(idx) = host.find_idx_by_owner(owner) {
                let vm = &mut host.plugins[idx].vm;
                let tbl = match vm.new_table() {
                    Ok(t) => t,
                    Err(e) => return (host, Err(e)),
                };
                for (i, m) in msgs.into_iter().enumerate() {
                    if let Err(e) = vm.table_set(tbl, LuaValue::Int((i + 1) as i64), LuaValue::Str(m)) {
                        return (host, Err(e));
                    }
                }
                Ok(LuaValue::Table(tbl))
            } else {
                Ok(LuaValue::Nil)
            };
            (host, val.map(|v| vec![v]))
        }
    }
}

fn extract_bot_id(vm: &LuaVm, arg: Option<&LuaValue>) -> Result<u32, LuaError> {
    match arg {
        Some(LuaValue::Table(tid)) => vm
            .table_get_str(*tid, "id")
            .as_i64()
            .map(|i| i as u32)
            .ok_or_else(|| LuaError::InvalidApi("expected bot/entity handle with id".to_string())),
        Some(LuaValue::Int(id)) => Ok(*id as u32),
        _ => Err(LuaError::InvalidApi("expected bot/entity handle or id".to_string())),
    }
}

fn lua_values_equal(a: &LuaValue, b: &LuaValue) -> bool {
    match (a, b) {
        (LuaValue::Nil, LuaValue::Nil) => true,
        (LuaValue::Bool(x), LuaValue::Bool(y)) => x == y,
        (LuaValue::Int(x), LuaValue::Int(y)) => x == y,
        (LuaValue::Float(x), LuaValue::Float(y)) => (x - y).abs() <= 1e-6,
        (LuaValue::Int(x), LuaValue::Float(y)) => (*x as f64 - y).abs() <= 1e-6,
        (LuaValue::Float(x), LuaValue::Int(y)) => (x - *y as f64).abs() <= 1e-6,
        (LuaValue::Str(x), LuaValue::Str(y)) => x == y,
        _ => false,
    }
}
