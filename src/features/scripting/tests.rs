//! Testy jednostkowe i integracyjne fazy F2: VM Lua 5.4, sandbox, watchdog paliwa/pamięci,
//! scheduler + korutyny, `ScriptStore`, `EventBus`, `/script` hot-reload oraz mini-tryb gry.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ServerPacket;
use crate::features::player::DeathCause;
use crate::features::server::api::{
    BlockBreakEvent, PlayerChatEvent, PlayerDamageEvent, PlayerDeathEvent, PlayerRespawnEvent,
    ServerEvent,
};
use crate::features::server::{
    OpsStore, PermissionLevel, ServerCore, ServerCoreConfig, ServerOutgoing, WorldPersistence,
};
use crate::features::world::DimensionId;

use super::lua::{LuaError, LuaValue, LuaVm, VmStep};
use super::{
    parse_manifest_json, validate_relative_script_path, PluginStatus, PluginStore, ScriptKind,
    ScriptLimits, ScriptPackage,
};

fn test_core() -> ServerCore {
    let mut cfg = ServerCoreConfig::default();
    cfg.spawn_protection = 0;
    cfg.enable_weather = false;
    cfg.spawn_mobs = false;
    ServerCore::new(
        cfg,
        OpsStore::memory(PermissionLevel::Owner),
        WorldPersistence::Memory,
    )
}

fn run_lua_chunk(src: &str, fuel_limit: u64, mem_limit: usize) -> Result<Vec<LuaValue>, LuaError> {
    let mut vm = LuaVm::new(mem_limit);
    let cl = vm.load_chunk("test.lua", src)?;
    let tid = vm.spawn_thread(cl, Vec::new())?;
    let mut fuel = fuel_limit;
    match vm.step(tid, &mut fuel)? {
        VmStep::Returned(vals) => Ok(vals),
        VmStep::OutOfFuel => Err(LuaError::OutOfFuel),
        VmStep::Yielded(_) => Err(LuaError::Runtime("unexpected yield".to_string())),
        VmStep::HostCall { .. } => Err(LuaError::Runtime("unexpected host call".to_string())),
    }
}

#[test]
fn lua_vm_closures_recursion_metatables_and_patterns() {
    let vals = run_lua_chunk(
        r##"
        local function make_counter(start)
            local n = start
            return function(step)
                n = n + (step or 1)
                return n
            end
        end
        local c = make_counter(10)
        local a = c()
        local b = c(5)

        local function fact(k)
            if k <= 1 then return 1 end
            return k * fact(k - 1)
        end

        local Vec = {}
        Vec.__index = Vec
        function Vec.__add(u, v)
            return setmetatable({ x = u.x + v.x, y = u.y + v.y }, Vec)
        end
        function Vec:sum()
            return self.x + self.y
        end
        local v1 = setmetatable({ x = 3, y = 4 }, Vec)
        local v2 = setmetatable({ x = 10, y = 20 }, Vec)
        local v3 = v1 + v2

        local key, num = ("score=42"):match("(%a+)=(%d+)")
        local replaced = ("abc 123 def 456"):gsub("%d+", "#")
        local ok, err = pcall(function() error("boom") end)
        return a, b, fact(5), v3:sum(), key, tonumber(num), replaced, ok, type(err)
        "##,
        50_000,
        2 * 1024 * 1024,
    )
    .expect("chunk should execute cleanly");

    assert_eq!(vals[0].as_i64(), Some(11));
    assert_eq!(vals[1].as_i64(), Some(16));
    assert_eq!(vals[2].as_i64(), Some(120));
    assert_eq!(vals[3].as_i64(), Some(37));
    assert_eq!(vals[4].as_str(), Some("score"));
    assert_eq!(vals[5].as_i64(), Some(42));
    assert_eq!(vals[6].as_str(), Some("abc # def #"));
    assert_eq!(vals[7].is_truthy(), false);
    assert_eq!(vals[8].as_str(), Some("string"));
}

#[test]
fn sandbox_blocks_dangerous_globals_and_path_traversal_require() {
    assert!(validate_relative_script_path("../secret.lua").is_err());
    assert!(validate_relative_script_path("/etc/passwd").is_err());
    assert!(validate_relative_script_path("sub\\evil.lua").is_err());
    assert_eq!(
        validate_relative_script_path("./lib/utils.lua").unwrap(),
        "lib/utils.lua"
    );

    let mut core = test_core();
    let pkg = ScriptPackage::from_inline(
        "sandbox_check",
        ScriptKind::Plugin,
        r#"
        assert(io == nil, "io must be absent")
        assert(debug == nil, "debug must be absent")
        assert(loadfile == nil, "loadfile must be absent")
        assert(dofile == nil, "dofile must be absent")
        assert(os.execute == nil, "os.execute must be absent")
        assert(os.getenv == nil, "os.getenv must be absent")

        local ok_bad = pcall(function() require("../escape") end)
        assert(not ok_bad, "path traversal require must fail")

        local helper = require("lib.helper")
        store.global:set("answer", helper.double(21))
        "#,
    )
    .with_file(
        "lib/helper.lua",
        "local M = {} function M.double(x) return x * 2 end return M",
    );

    core.load_script_package(pkg)
        .expect("sandbox plugin should load");
    let stored = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("sandbox_check")
        .and_then(|s| s.get_global("answer"))
        .cloned();
    assert_eq!(stored, Some(super::StoreValue::Int(42)));
}

#[test]
fn fuel_watchdog_aborts_infinite_loop_and_auto_suspends_plugin() {
    let mut core = test_core();
    let pkg = ScriptPackage::from_inline(
        "runaway",
        ScriptKind::Plugin,
        r#"
        events.on("player.chat", function(ev)
            while true do end
        end)
        "#,
    )
    .with_limits(ScriptLimits {
        instruction_fuel: 2_000,
        memory_limit_bytes: 1024 * 1024,
        max_consecutive_faults: 3,
    });
    core.load_script_package(pkg).expect("registration ok");

    for _ in 0..3 {
        let mut ev = ServerEvent::PlayerChat(PlayerChatEvent {
            player_id: 1,
            sender: "Alice".to_string(),
            message: "hi".to_string(),
            cancelled: false,
        });
        let _ = core.dispatch_event(&mut ev);
    }

    let info = core
        .scripts
        .as_ref()
        .unwrap()
        .plugin_info("runaway")
        .expect("plugin info");
    assert_eq!(info.status, PluginStatus::Suspended);
    assert_eq!(info.fault_count, 3);
    assert!(core.api.events.total_listeners() == 0);
}

#[test]
fn memory_cap_stops_runaway_table_allocation() {
    let res = run_lua_chunk(
        r#"
        local t = {}
        for i = 1, 100000 do
            t[i] = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
        end
        "#,
        500_000,
        128 * 1024,
    );
    assert!(matches!(res, Err(LuaError::OutOfMemory)));
}

#[test]
fn scheduler_timers_and_coroutines_wait_and_wait_event() {
    let mut core = test_core();
    let pkg = ScriptPackage::from_inline(
        "sched_test",
        ScriptKind::Plugin,
        r#"
        local log = {}
        local function push(tag)
            table.insert(log, tag)
            store.global:set("log", table.concat(log, ","))
        end

        task.after(0.2, function() push("after") end)
        local every_id = task.every(0.15, function() push("every") end)
        task.after(0.35, function() task.cancel(every_id) end)
        task.after_ticks(2, function() push("ticks2") end)

        task.spawn(function()
            push("coro_start")
            task.wait_ticks(1)
            push("coro_tick1")
            local ev = task.wait_event("player.chat", 5.0)
            if ev then
                push("coro_chat:" .. ev.message)
            end
        end)
        "#,
    );
    core.load_script_package(pkg).expect("sched_test loaded");

    // 10 ticków po 0.05s = 0.50s czasu symulacji
    for tick in 1..=10 {
        core.tick(0.05);
        if tick == 4 {
            let mut chat = ServerEvent::PlayerChat(PlayerChatEvent {
                player_id: 1,
                sender: "Bob".to_string(),
                message: "ready".to_string(),
                cancelled: false,
            });
            let _ = core.dispatch_event(&mut chat);
        }
    }

    let log_str = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("sched_test")
        .and_then(|s| s.get_global("log"))
        .and_then(|v| match v {
            super::StoreValue::Str(s) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("");

    assert!(log_str.contains("coro_start"), "log={log_str}");
    assert!(log_str.contains("coro_tick1"), "log={log_str}");
    assert!(log_str.contains("ticks2"), "log={log_str}");
    assert!(log_str.contains("after"), "log={log_str}");
    assert!(log_str.contains("every"), "log={log_str}");
    assert!(log_str.contains("coro_chat:ready"), "log={log_str}");
    // Po anulowaniu `every_id` w 0.35s nie powinno być aktywnych timerów
    let info = core.scripts.as_ref().unwrap().plugin_info("sched_test").unwrap();
    assert_eq!(info.active_timers, 0);
    assert_eq!(info.active_coros, 0);
}

#[test]
fn lua_events_cancel_mutate_and_reentrant_custom_emit() {
    let mut core = test_core();
    let pkg = ScriptPackage::from_inline(
        "ev_test",
        ScriptKind::Plugin,
        r#"
        events.on("block.break", function(ev)
            if ev.block == "bedrock" then
                ev.cancelled = true
            else
                ev.drop_items = false
            end
        end)

        events.on("player.chat", function(ev)
            ev.message = "[VIP] " .. ev.message
            events.emit("chat_audit", ev.sender)
        end)

        events.on("chat_audit", function(ev)
            store.global:set("last_auditor", ev.payload)
        end)

        events.on("player.damage", function(ev)
            ev.damage = ev.damage * 0.5
        end)

        events.on("player.death", function(ev)
            ev.keep_inventory = true
            ev.death_message = "Custom rip"
        end)

        events.on("player.respawn", function(ev)
            ev.pos.x = 100.5
            ev.pos.y = 40.0
            ev.pos.z = -20.5
        end)
        "#,
    );
    core.load_script_package(pkg).expect("ev_test loaded");

    let mut brk = ServerEvent::BlockBreak(BlockBreakEvent {
        player_id: 1,
        dimension: DimensionId::Overworld,
        pos: IVec3::new(0, 0, 0),
        block: BlockId::Bedrock,
        drop_items: true,
        cancelled: false,
    });
    assert!(!core.dispatch_event(&mut brk));

    let mut chat = ServerEvent::PlayerChat(PlayerChatEvent {
        player_id: 1,
        sender: "Alice".to_string(),
        message: "hello".to_string(),
        cancelled: false,
    });
    assert!(core.dispatch_event(&mut chat));
    if let ServerEvent::PlayerChat(c) = chat {
        assert_eq!(c.message, "[VIP] hello");
    }
    assert_eq!(
        core.scripts
            .as_ref()
            .unwrap()
            .store
            .plugin("ev_test")
            .and_then(|s| s.get_global("last_auditor")),
        Some(&super::StoreValue::Str("Alice".to_string()))
    );

    let mut dmg = ServerEvent::PlayerDamage(PlayerDamageEvent {
        victim_id: 1,
        attacker_id: None,
        cause: DeathCause::Fall,
        damage: 8.0,
        knockback_x: 0.0,
        knockback_z: 0.0,
        cancelled: false,
    });
    assert!(core.dispatch_event(&mut dmg));
    if let ServerEvent::PlayerDamage(d) = dmg {
        assert!((d.damage - 4.0).abs() < 1e-4);
    }

    let mut death = ServerEvent::PlayerDeath(PlayerDeathEvent {
        player_id: 1,
        cause: DeathCause::Fall,
        killer: None,
        keep_inventory: false,
        death_message: None,
    });
    core.dispatch_event(&mut death);
    if let ServerEvent::PlayerDeath(d) = death {
        assert!(d.keep_inventory);
        assert_eq!(d.death_message.as_deref(), Some("Custom rip"));
    }

    let mut resp = ServerEvent::PlayerRespawn(PlayerRespawnEvent {
        player_id: 1,
        dimension: DimensionId::Overworld,
        pos: Vec3::new(0.0, 20.0, 0.0),
    });
    core.dispatch_event(&mut resp);
    if let ServerEvent::PlayerRespawn(r) = resp {
        assert!((r.pos.x - 100.5).abs() < 1e-4);
        assert!((r.pos.z - (-20.5)).abs() < 1e-4);
    }
}

#[test]
fn script_command_hot_reload_preserves_store_and_prevents_leaks() {
    let mut core = test_core();
    core.add_player(1, "Admin".to_string(), Some(0), true, (8.5, 40.0, 8.5), 0);

    let pkg = ScriptPackage::from_inline(
        "counter_plugin",
        ScriptKind::Plugin,
        r#"
        local boot = (store.global:get("boots") or 0) + 1
        store.global:set("boots", boot)

        events.on("player.chat", function(ev) end)
        task.every(1.0, function() end)

        commands.register("boots", {
            description = "Shows boot count",
            handler = function(ctx)
                local b = store.global:get("boots") or 0
                if ctx.player then
                    ctx.player:send_message("BOOTS=" .. tostring(b))
                end
            end
        })
        "#,
    );
    core.load_script_package(pkg).expect("load ok");
    assert_eq!(core.api.events.total_listeners(), 1);
    assert_eq!(core.api.commands.len(), 1);

    // Hot-reload via `/script reload counter_plugin`
    core.execute_command(Some(1), "/script reload counter_plugin");
    assert_eq!(core.api.events.total_listeners(), 1);
    assert_eq!(core.api.commands.len(), 1);
    let info = core
        .scripts
        .as_ref()
        .unwrap()
        .plugin_info("counter_plugin")
        .unwrap();
    assert_eq!(info.active_timers, 1);

    let _ = core.drain_outgoing();
    core.execute_command(Some(1), "/boots");
    let msgs: Vec<String> = core
        .drain_outgoing()
        .into_iter()
        .filter_map(|o| match o {
            ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, .. }) => Some(text),
            _ => None,
        })
        .collect();
    assert!(msgs.iter().any(|m| m.contains("BOOTS=2")), "msgs={msgs:?}");

    // Wyłączenie usuwa wszystkie zasoby
    core.execute_command(Some(1), "/script disable counter_plugin");
    assert_eq!(core.api.events.total_listeners(), 0);
    assert_eq!(core.api.commands.len(), 0);

    // Weryfikacja serializacji JSON `PluginStore`
    let json = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("counter_plugin")
        .unwrap()
        .to_json();
    let restored = PluginStore::from_json(&json).expect("valid store json");
    assert_eq!(restored.get_global("boots"), Some(&super::StoreValue::Int(2)));
}

#[test]
fn mini_gamemode_parkour_island_with_world_regions_and_player_api() {
    let manifest_json = r#"{
        "id": "mini_parkour",
        "name": "Mini Parkour",
        "version": "1.0.0",
        "author": "RustCraft",
        "entry": "init.lua",
        "limits": { "instruction_fuel": 150000, "memory_mb": 8 }
    }"#;
    let manifest = parse_manifest_json(manifest_json, ScriptKind::Gamemode).expect("manifest");
    assert_eq!(manifest.id, "mini_parkour");

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Runner".to_string(), Some(0), false, (2.5, 22.0, 2.5), 0);

    let mut pkg = ScriptPackage::from_inline(
        "mini_parkour",
        ScriptKind::Gamemode,
        r#"
        worlds.fill("overworld", 2, 20, 2, 4, 20, 4, "gold_block")
        regions.define_box("finish", "overworld", {x=2, y=20, z=2}, {x=4, y=24, z=4}, { pvp = false, build = false })

        commands.register("kit", {
            description = "Gives parkour kit",
            handler = function(ctx)
                if ctx.player then
                    ctx.player:give("stone", 16)
                    ctx.player:teleport(3.5, 22.0, 3.5)
                    store.player(ctx.player):set("started", true)
                end
            end
        })
        "#,
    );
    pkg.manifest = manifest;
    core.load_script_package(pkg).expect("gamemode loaded");

    assert_eq!(
        core.world.get_block(DimensionId::Overworld, IVec3::new(3, 20, 3)),
        BlockId::GoldBlock
    );

    core.execute_command(Some(1), "/kit");
    let p = core.players.get(&1).unwrap();
    assert!((p.x - 3.5).abs() < 1e-4);
    assert_eq!(p.inventory.count_item(BlockId::Stone), 16);
    assert_eq!(
        core.scripts
            .as_ref()
            .unwrap()
            .store
            .plugin("mini_parkour")
            .and_then(|s| s.get_player("runner", "started")),
        Some(&super::StoreValue::Bool(true))
    );
}

#[test]
fn f3_lua_ui_teams_items_dialog_and_fx_end_to_end() {
    use crate::features::net::protocol::{ClientPacket, HudOverlayOp, ScriptModalKind};

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "Hero".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);
    core.add_player(2, "Ally".to_string(), Some(0), false, (9.5, 40.0, 8.5), 0);

    let pkg = ScriptPackage::from_inline(
        "f3_e2e",
        ScriptKind::Plugin,
        r#"
        local p1 = players.get(1)
        local p2 = players.get(2)

        local wand = items.create({
            block = "gold_ingot",
            count = 1,
            name = "Leap Wand",
            lore = {"Right-click to leap"},
            tag = "leap_wand",
            glint = true,
            color = "gold",
        })
        p1:give(wand, 1)
        p1:give("gold_ingot", 3)
        store.global:set("wand_cnt", p1:count_item(wand))
        store.global:set("total_gold", p1:count_item("gold_ingot"))

        teams.create("blue", { prefix = "BLU", color = "blue", friendly_fire = false })
        teams.add("blue", p1)
        p2:set_team("blue")
        store.global:set("team_members", #teams.members("blue"))
        store.global:set("team_prefix", teams.get("blue").prefix)

        p1:send_title("ARENA", "Fight!", 0.2, 2.0, 0.4)
        p1:send_actionbar("Ready", 1.5)
        ui.sidebar_set(p1, "Score", { "Kills: 0", "Coins: 10" })
        ui.bossbar_show(p1, "dragon", "Dragon", 0.8, { 220, 60, 120 })
        ui.bossbar_update("dragon", 0.5, "Dragon Enraged")

        events.on("item.use", function(ev)
            store.global:set("used_tag", ev.tag or "")
            if ev.tag == "leap_wand" and ev.player then
                ev.player:set_velocity(0, 10.0, 3.0)
                ev.player:play_sound("uiclick", 0.9, 1.2)
                ev.world:spawn_particles("flame", 8.5, 41.0, 8.5, 16, 0.5, { 255, 120, 20 })
            end
        end)

        events.on("ui.modal_click", function(ev)
            if ev.modal_id == "shop" then
                store.global:set("shop_slot", ev.slot)
                store.global:set("shop_btn", ev.button)
                store.global:set("shop_meta", ev.meta_id)
                ui.close_modal(ev.player, "shop")
            end
        end)

        ui.open_grid(p1, "shop", "SkyShop", 1, {
            { slot = 0, item = wand },
        })

        task.spawn(function()
            task.wait_ticks(1)
            ui.open_dialog(p1, "elder", "Elder", "Accept trial?", {
                { id = "yes", label = "Accept" },
                { id = "no", label = "Decline" },
            })
            local picked = task.wait_dialog(p1, "elder", 5.0)
            store.global:set("dialog_pick", picked or "none")
        end)
        "#,
    );

    core.load_script_package(pkg).expect("f3_e2e loaded");
    core.flush_api_sync();

    let init_out = core.drain_outgoing();
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::Broadcast(ServerPacket::ItemMetaSync { entries }) if !entries.is_empty())));
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::Broadcast(ServerPacket::TeamSync { teams, assignments }) if teams.len() == 1 && assignments.len() == 2)));
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::HudOverlay { op: HudOverlayOp::ShowTitle { .. } }))));
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::HudOverlay { op: HudOverlayOp::SetSidebar { .. } }))));
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::HudOverlay { op: HudOverlayOp::UpsertBossBar { progress, .. } }) if (*progress - 0.5).abs() < 1e-4)));
    assert!(init_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::ScriptModalOpen { modal_id, kind: ScriptModalKind::Grid { rows: 1, items }, .. }) if modal_id == "shop" && items.len() == 1 && items[0].item.meta_id != 0)));

    // Use wand in hotbar slot 0
    let _ = core.handle_client_packet(
        1,
        ClientPacket::UseHeldItem {
            dimension: 0,
            target_block: Some((8, 39, 8)),
        },
        None,
        true,
    );
    let use_out = core.drain_outgoing();
    assert!(use_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::PlayerVelocity { vy, .. }) if (*vy - 10.0).abs() < 1e-4)));
    assert!(use_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::CustomSound { sound_name, .. }) if sound_name == "uiclick")));
    assert!(use_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::ParticleBurst { kind, count: 16, .. }) if kind == "flame")));

    // Click grid shop slot 0 (right-click -> button 1), then let task.wait_ticks(1) open NPC dialog
    let _ = core.handle_client_packet(
        1,
        ClientPacket::ScriptModalAction {
            modal_id: "shop".to_string(),
            action_kind: 0,
            index: 0,
            button: 1,
        },
        None,
        true,
    );
    core.tick(0.05);
    let mid_out = core.drain_outgoing();
    assert!(mid_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::ScriptModalClose { modal_id }) if modal_id == "shop")));
    assert!(mid_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::ScriptModalOpen { modal_id, kind: ScriptModalKind::Dialog { choices, .. }, .. }) if modal_id == "elder" && choices.len() == 2)));

    // Choose option 0 ("yes") in NPC dialog and wake coroutine
    let _ = core.handle_client_packet(
        1,
        ClientPacket::ScriptModalAction {
            modal_id: "elder".to_string(),
            action_kind: 0,
            index: 0,
            button: 0,
        },
        None,
        true,
    );
    let dlg_out = core.drain_outgoing();
    assert!(dlg_out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::ScriptModalClose { modal_id }) if modal_id == "elder")));

    let ps = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("f3_e2e")
        .unwrap();
    assert_eq!(ps.get_global("wand_cnt"), Some(&super::StoreValue::Int(1)));
    assert_eq!(ps.get_global("total_gold"), Some(&super::StoreValue::Int(4)));
    assert_eq!(ps.get_global("team_members"), Some(&super::StoreValue::Int(2)));
    assert_eq!(
        ps.get_global("team_prefix"),
        Some(&super::StoreValue::Str("BLU".to_string()))
    );
    assert_eq!(
        ps.get_global("used_tag"),
        Some(&super::StoreValue::Str("leap_wand".to_string()))
    );
    assert_eq!(ps.get_global("shop_slot"), Some(&super::StoreValue::Int(0)));
    assert_eq!(ps.get_global("shop_btn"), Some(&super::StoreValue::Int(1)));
    assert!(matches!(ps.get_global("shop_meta"), Some(super::StoreValue::Int(m)) if *m > 0));
    assert_eq!(
        ps.get_global("dialog_pick"),
        Some(&super::StoreValue::Str("yes".to_string()))
    );
}

#[test]
fn f4_lua_multiworld_schematics_npcs_and_holograms_end_to_end() {
    use crate::features::net::protocol::HologramOp;

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.add_player(1, "SkyPlayer".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);

    let pkg = ScriptPackage::from_inline(
        "f4_e2e",
        ScriptKind::Gamemode,
        r#"
        local p = players.get(1)
        local tpl = worlds.create("bw_tpl", { generator = "void", env = "overworld" })
        tpl:set_block({x=0, y=30, z=0}, "gold_block")
        tpl:fill({x=0, y=29, z=0}, {x=2, y=29, z=2}, "stone")
        tpl:replace({x=0, y=29, z=0}, {x=2, y=29, z=2}, "stone", "cobblestone")
        tpl:set_rule("pvp", false)
        tpl:set_rule("void_kill_y", -20)
        tpl:lock_time(true)
        tpl:set_time(180)

        local saved_vol = tpl:save_schematic("starter_island", {x=0, y=29, z=0}, {x=2, y=30, z=2}, {
            spawn = {x=1, y=31, z=1}
        })
        store.global:set("saved_vol", saved_vol)
        store.global:set("pvp_rule", tpl:get_rule("pvp"))

        local match = worlds.clone_template("bw_tpl", "bw_arena_1")
        local pasted = match:paste_schematic("starter_island", {x=10, y=30, z=10}, { rotation = 90 })
        store.global:set("pasted_blocks", pasted.blocks_placed)
        store.global:set("has_spawn_marker", pasted.markers.spawn ~= nil)

        local snap = match:snapshot({x=0, y=29, z=0}, {x=2, y=30, z=2})
        match:set_block({x=0, y=30, z=0}, "dirt")
        match:restore_snapshot(snap)
        local restored_blk = match:get_block({x=0, y=30, z=0})
        store.global:set("restored_blk", restored_blk)

        local hit = match:raycast({x=0.5, y=34.0, z=0.5}, {x=0.0, y=-1.0, z=0.0}, 10.0)
        store.global:set("ray_hit", hit and hit.block or "none")

        local holo = entities.spawn_hologram(match, {x=0.5, y=32.5, z=0.5}, { "&eGold Gen", "&fTier I" })
        holo:set_lines({ "&eGold Gen", "&aTier II" })

        local npc = entities.spawn_mob(worlds.main(), "humanoid", {x=10.5, y=40.0, z=8.5}, {
            custom_name = "&6Shopkeeper",
            no_ai = true,
            invulnerable = true,
            tags = { "shop_npc", "lobby" }
        })
        npc:add_tag("vip")
        store.global:set("npc_has_tag", npc:has_tag("shop_npc"))
        store.global:set("by_tag_cnt", #entities.by_tag("vip"))
        store.global:set("npc_id", npc.id)

        p:teleport({x=0.5, y=32.0, z=0.5}, match)
        store.global:set("player_world", players.get(1).world)
        store.global:set("world_count", #worlds.list())

        commands.register("endmatch", {
            handler = function(ctx)
                worlds.destroy("bw_arena_1")
            end
        })
        "#,
    );

    core.load_script_package(pkg).expect("f4_e2e loaded");
    core.flush_api_sync();

    let out = core.drain_outgoing();
    assert!(out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::WorldReset { .. }))));
    assert!(out
        .iter()
        .any(|o| matches!(o, ServerOutgoing::ToPlayer(1, ServerPacket::HologramSync { ops })
            if ops.iter().any(|op| matches!(op, HologramOp::Upsert(e) if e.lines.len() == 2)))));

    let ps = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("f4_e2e")
        .unwrap();
    assert_eq!(ps.get_global("saved_vol"), Some(&super::StoreValue::Int(18)));
    assert_eq!(ps.get_global("pvp_rule"), Some(&super::StoreValue::Bool(false)));
    assert_eq!(ps.get_global("pasted_blocks"), Some(&super::StoreValue::Int(18)));
    assert_eq!(
        ps.get_global("has_spawn_marker"),
        Some(&super::StoreValue::Bool(true))
    );
    assert_eq!(
        ps.get_global("restored_blk"),
        Some(&super::StoreValue::Str("goldblock".to_string()))
    );
    assert_eq!(
        ps.get_global("ray_hit"),
        Some(&super::StoreValue::Str("goldblock".to_string()))
    );
    assert_eq!(ps.get_global("npc_has_tag"), Some(&super::StoreValue::Bool(true)));
    assert_eq!(ps.get_global("by_tag_cnt"), Some(&super::StoreValue::Int(1)));
    assert_eq!(
        ps.get_global("player_world"),
        Some(&super::StoreValue::Str("bw_arena_1".to_string()))
    );
    assert_eq!(ps.get_global("world_count"), Some(&super::StoreValue::Int(4)));

    // Destroying bw_arena_1 evacuates player 1 back to Overworld (world_id = 0).
    core.execute_command(Some(1), "/endmatch");
    assert_eq!(core.players[&1].world_id, 0);
    assert!(core.worlds.resolve_id("bw_arena_1").is_none());
}

#[test]
fn f5_profiler_tracks_events_commands_timers_and_cmd_script() {
    use crate::core::math::IVec3;
    use crate::features::net::protocol::ClientPacket;
    use crate::features::server::PermissionLevel;

    let mut core = test_core();
    core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
    core.world.set_block(DimensionId::Overworld, IVec3::new(9, 40, 8), BlockId::Stone);
    core.add_player(1, "ProfTester".to_string(), Some(0), false, (8.5, 40.0, 8.5), 0);
    core.ops.grant_op("ProfTester", Some(PermissionLevel::Owner));
    if let Some(p) = core.players.get_mut(&1) {
        p.permission_level = PermissionLevel::Owner;
    }

    let pkg = ScriptPackage::from_inline(
        "prof_demo",
        ScriptKind::Plugin,
        r#"
        commands.register("work", {
            handler = function(ctx)
                local sum = 0
                for i = 1, 200 do sum = sum + i end
                if ctx.player then
                    ctx.player:send_message("sum=" .. tostring(sum))
                end
            end
        })
        events.on("block.break", function(ev)
            store.global:set("broken_once", true)
        end)
        task.after(0.05, function()
            store.global:set("timer_fired", true)
        end)
        "#,
    );
    core.load_script_package(pkg).expect("prof_demo loaded");
    core.execute_command(Some(1), "/work");
    let sim_time = core.sim_time;
    if let Some(p) = core.players.get_mut(&1) {
        p.mining_state = Some((DimensionId::Overworld, IVec3::new(9, 40, 8), sim_time - 60.0));
    }
    let _ = core.handle_client_packet(
        1,
        ClientPacket::BlockChange {
            x: 9,
            y: 40,
            z: 8,
            block: 0,
            dimension: 0,
        },
        None,
        true,
    );
    core.tick(0.05);
    core.tick(0.05);

    let rows = core.scripts.as_ref().unwrap().profiler.snapshot_sorted();
    assert!(rows.iter().any(|r| r.plugin_id == "prof_demo" && r.category == "init"));
    assert!(rows.iter().any(|r| r.plugin_id == "prof_demo" && r.category == "cmd:/work"));
    assert!(rows.iter().any(|r| r.plugin_id == "prof_demo" && r.category == "event:block.break"));
    assert!(rows.iter().any(|r| r.plugin_id == "prof_demo" && r.category == "timer"));

    let _ = core.drain_outgoing();
    core.execute_command(Some(1), "/script profile");
    let out = core.drain_outgoing();
    assert!(out.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, .. })
            if text.contains("prof_demo")
    )));

    core.execute_command(Some(1), "/script profile reset");
    assert!(core.scripts.as_ref().unwrap().profiler.snapshot_sorted().is_empty());

    let _ = core.drain_outgoing();
    core.execute_command(Some(1), "/script profile 5");
    let out_win = core.drain_outgoing();
    assert!(out_win.iter().any(|o| matches!(
        o,
        ServerOutgoing::ToPlayer(1, ServerPacket::ChatMessage { text, .. })
            if text.contains("Started script profile capture") && text.contains("5")
    )));
}

#[test]
fn f5_luals_generator_contains_all_core_modules_and_writes_file() {
    let defs = super::generate_luals_definitions();
    for needle in [
        "---@meta",
        "---@class PlayerHandle",
        "---@class WorldHandle",
        "---@class EntityHandle",
        "---@class HologramHandle",
        "server = {}",
        "events = {}",
        "commands = {}",
        "task = {}",
        "players = {}",
        "worlds = {}",
        "ui = {}",
        "teams = {}",
        "items = {}",
        "regions = {}",
        "entities = {}",
        "store = {}",
        "test = {}",
    ] {
        assert!(defs.contains(needle), "missing LuaLS token: {needle}");
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "rustcraft_f5_luals_{}.lua",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp_path);
    super::write_luals_definitions(&tmp_path).expect("write_luals_definitions");
    let on_disk = std::fs::read_to_string(&tmp_path).expect("read generated types");
    assert_eq!(on_disk, defs);
    let _ = std::fs::remove_file(&tmp_path);
}

#[test]
fn f5_headless_test_runner_bots_events_modals_and_assertions() {
    let gm_pkg = ScriptPackage::from_inline(
        "arena_gm",
        ScriptKind::Gamemode,
        r#"
        commands.register("ping", {
            handler = function(ctx)
                if ctx.player then
                    ctx.player:send_message("pong from arena")
                end
            end
        })

        events.on("block.break", function(ev)
            if ev.block == "goldblock" then
                ev.cancelled = true
                if ev.player then ev.player:send_message("Protected block!") end
            end
        end)

        local guide = entities.spawn_mob(worlds.main(), "humanoid", { x = 10.0, y = 5.0, z = 8.5 }, {
            custom_name = "Guide",
            no_ai = true,
            invulnerable = true,
            tags = { "guide_npc" }
        })

        events.on("entity.interact", function(ev)
            if ev.entity_id == guide.id and ev.player then
                ui.open_dialog(ev.player, "guide_dlg", "Guide", "Ready for battle?", {
                    { id = "accept", label = "Accept" },
                    { id = "skip", label = "Skip" },
                })
            end
        end)

        events.on("ui.modal_click", function(ev)
            if ev.modal_id == "guide_dlg" and ev.player then
                store.global:set("choice_idx", ev.slot)
                ev.player:send_message("Quest accepted!")
                ui.close_modal(ev.player, "guide_dlg")
            end
        end)
        "#,
    );

    let test_lua = r#"
        local bot = test.spawn_bot("RunnerBot", {
            gamemode = "survival",
            pos = { x = 8.5, y = 5.0, z = 8.5 },
            op = true
        })
        test.assert(bot ~= nil, "bot must spawn")
        test.assert_eq(players.count(), 1, "one bot online")

        test.command(bot, "/ping")
        local msgs = test.drain_messages(bot)
        local got_pong = false
        for _, m in ipairs(msgs) do
            if m:find("pong from arena", 1, true) then got_pong = true end
        end
        test.assert(got_pong, "bot received /ping reply")

        worlds.main():set_block({ x = 9, y = 5, z = 8 }, "gold_block")
        test.break_block(bot, { x = 9, y = 5, z = 8 })
        test.assert_eq(worlds.main():get_block({ x = 9, y = 5, z = 8 }), "goldblock", "gold block protected")

        local npcs = entities.by_tag("guide_npc")
        test.assert_eq(#npcs, 1, "guide npc found")
        test.interact_mob(bot, npcs[1])
        local clicked = test.click_modal(bot, 0, 0)
        test.assert(clicked, "dialog button clicked")
        local dlg_msgs = test.drain_messages(bot)
        local got_quest = false
        for _, m in ipairs(dlg_msgs) do
            if m:find("Quest accepted!", 1, true) then got_quest = true end
        end
        test.assert(got_quest, "quest confirmation received")

        local timer_done = false
        task.after(0.15, function()
            timer_done = true
        end)
        test.tick(5)
        test.assert(timer_done, "timer fired after ticks")

        test.move_bot(bot, { x = 9.0, y = 5.0, z = 8.5 })
        test.assert(test.remove_bot(bot), "bot removed")
        test.assert_eq(players.count(), 0, "zero players left")
    "#;

    let report = super::run_headless_test_source("arena_flow", test_lua, vec![gm_pkg]);
    assert!(report.passed, "headless test failed: {:?}", report.error);
    assert!(report.assertions >= 9, "expected >= 9 assertions, got {}", report.assertions);
    assert!(report.ticks_simulated >= 5);

    let fail = super::run_headless_test_source(
        "fail_case",
        r#"test.assert_eq(1, 2, "math check")"#,
        Vec::new(),
    );
    assert!(!fail.passed);
    assert!(fail
        .error
        .as_deref()
        .unwrap_or("")
        .contains("test.assert_eq failed"));
}

#[test]
fn f5_singleplayer_local_session_loads_slot_scripts_and_persists_store() {
    use crate::core::math::Vec3;
    use crate::features::net::protocol::InventorySnapshot;
    use crate::features::server::LocalServerSession;
    use crate::features::world::{World, WorldGeneratorType};

    let tmp_dir = std::env::temp_dir().join(format!(
        "rustcraft_f5_sp_slot_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let scripts_dir = tmp_dir.join("scripts");
    std::fs::create_dir_all(&scripts_dir).expect("create scripts dir");
    std::fs::write(
        scripts_dir.join("main.lua"),
        r#"
        events.on("player.join", function(ev)
            local visits = (store.global:get("visits") or 0) + 1
            store.global:set("visits", visits)
            ev.player:send_message("Welcome visit #" .. tostring(visits))
        end)
        commands.register("story", {
            handler = function(ctx)
                if ctx.player then
                    ctx.player:send_message("visits=" .. tostring(store.global:get("visits") or 0))
                end
            end
        })
        "#,
    )
    .expect("write slot main.lua");

    let empty_inv = || InventorySnapshot {
        selected_hotbar_slot: 0,
        hotbar: std::array::from_fn(|_| None),
        main: std::array::from_fn(|_| None),
        armor: std::array::from_fn(|_| None),
        offhand: None,
        cursor: None,
    };

    {
        let world = World::new_with_generator(42, WorldGeneratorType::Superflat);
        let (mut s1, _) = LocalServerSession::from_world_with_script_dir(
            1,
            world,
            Vec3::new(8.5, 6.0, 8.5),
            "SoloHero".to_string(),
            4,
            empty_inv(),
            Some(&tmp_dir),
        );
        let visits1 = s1
            .core
            .scripts
            .as_ref()
            .unwrap()
            .store
            .plugin("map_script")
            .and_then(|p| p.get_global("visits"))
            .cloned();
        assert_eq!(visits1, Some(super::StoreValue::Int(1)));

        let saved = s1.save_script_stores().expect("save_script_stores");
        assert!(saved >= 1);
        assert!(tmp_dir.join("script_data").join("map_script.json").is_file());
    }

    {
        let world2 = World::new_with_generator(42, WorldGeneratorType::Superflat);
        let (s2, _) = LocalServerSession::from_world_with_script_dir(
            1,
            world2,
            Vec3::new(8.5, 6.0, 8.5),
            "SoloHero".to_string(),
            4,
            empty_inv(),
            Some(&tmp_dir),
        );
        let visits2 = s2
            .core
            .scripts
            .as_ref()
            .unwrap()
            .store
            .plugin("map_script")
            .and_then(|p| p.get_global("visits"))
            .cloned();
        assert_eq!(visits2, Some(super::StoreValue::Int(2)));
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn sandbox_blocks_restricted_server_execute_and_script_types_escape() {
    let mut core = test_core();
    let pkg = ScriptPackage::from_inline(
        "sandbox_probe",
        ScriptKind::Plugin,
        r#"
            local ok_op = pcall(function() server.execute("/op Evil") end)
            local ok_stop = pcall(function() server.execute("/stop") end)
            local ok_script = pcall(function() server.execute("/script types server.properties") end)
            store.global:set("ok_op", ok_op)
            store.global:set("ok_stop", ok_stop)
            store.global:set("ok_script", ok_script)
        "#,
    );
    core.load_script_package(pkg).expect("sandbox_probe loaded");
    let ps = core
        .scripts
        .as_ref()
        .unwrap()
        .store
        .plugin("sandbox_probe")
        .unwrap();
    assert_eq!(ps.get_global("ok_op"), Some(&super::StoreValue::Bool(false)));
    assert_eq!(ps.get_global("ok_stop"), Some(&super::StoreValue::Bool(false)));
    assert_eq!(ps.get_global("ok_script"), Some(&super::StoreValue::Bool(false)));
    assert_eq!(core.ops.level_for("Evil"), PermissionLevel::Player);

    // Direct /script types outside types/*.lua must be rejected
    core.drain_outgoing();
    core.execute_command(None, "/script types server.properties");
    let out = core.drain_outgoing();
    assert!(out.iter().any(|ev| matches!(
        ev,
        ServerOutgoing::ConsoleLog(msg) if msg.contains("Invalid path")
    )));
}

fn run_reference_gamemode_test(gamemode: &str, test_file: &str, min_assertions: u32) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let gm_dir = root.join("gamemodes").join(gamemode);
    let script_path = root.join("tests").join("scripting").join(test_file);
    let report = super::run_headless_test_script(&script_path, &[], Some(&gm_dir));
    assert!(
        report.passed,
        "reference gamemode '{}' failed ({}): {:?}",
        gamemode,
        script_path.display(),
        report.error
    );
    assert!(
        report.assertions >= min_assertions,
        "reference gamemode '{}' ran only {} assertions (expected >= {})",
        gamemode,
        report.assertions,
        min_assertions
    );
}

#[test]
fn f6_reference_gamemode_parkour() {
    run_reference_gamemode_test("parkour", "parkour_test.lua", 9);
}

#[test]
fn f6_reference_gamemode_skyblock() {
    run_reference_gamemode_test("skyblock", "skyblock_test.lua", 9);
}

#[test]
fn f6_reference_gamemode_bedwars_mini() {
    run_reference_gamemode_test("bedwars_mini", "bedwars_mini_test.lua", 18);
}

#[test]
fn f6_reference_gamemode_story_demo() {
    run_reference_gamemode_test("story_demo", "story_demo_test.lua", 11);
}


