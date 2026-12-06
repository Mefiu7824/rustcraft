//! Zarządca pluginów i trybów gry (`ScriptHost`): cykl życia, hot-reload bez wycieków zasobów,
//! izolacja błędów z auto-zawieszaniem, scheduler ticków oraz re-entrancyjna trampolina Lua <-> `ServerCore`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::features::player::DeathCause;
use crate::features::server::api::{OwnerId, ScriptCommandContext, ServerEvent};
use crate::features::server::{ServerCore, ServerOutgoing};

use super::bindings::{
    apply_lua_event_mutations, build_player_handle, dispatch_host_call, event_kind_to_name,
    event_to_lua_table, install_host_api, install_test_api, HostAction, HostMetatables,
};
use super::lua::{LuaError, LuaValue, LuaVm, ThreadId, VmStep};
use super::manifest::{
    discover_plugins_in_dir, load_package_from_dir, load_save_slot_packages, ScriptKind,
    ScriptManifest, ScriptPackage,
};
use super::profiler::ScriptProfiler;
use super::scheduler::{DueWork, ScriptScheduler};
use super::store::{ScriptStore, StoreValue};
use super::test_runner::{execute_test_op, HeadlessTestState};

/// Status załadowanego pluginu lub gamemode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    Active,
    Suspended,
    Disabled,
}

impl PluginStatus {
    pub fn label(self) -> &'static str {
        match self {
            PluginStatus::Active => "active",
            PluginStatus::Suspended => "suspended",
            PluginStatus::Disabled => "disabled",
        }
    }
}

/// Krótkie podsumowanie stanu pluginu dla komend `/script list` oraz `/script info`.
#[derive(Clone, Debug)]
pub struct PluginSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub kind: ScriptKind,
    pub status: PluginStatus,
    pub fault_count: u32,
    pub last_error: Option<String>,
    pub memory_bytes: usize,
    pub memory_limit: usize,
    pub active_timers: usize,
    pub active_coros: usize,
}

/// Pojedynczy załadowany plugin lub tryb gry z własną, odizolowaną maszyną `LuaVm`.
pub struct ScriptPlugin {
    pub manifest: ScriptManifest,
    pub package: ScriptPackage,
    pub owner: OwnerId,
    pub vm: LuaVm,
    pub metatables: HostMetatables,
    pub status: PluginStatus,
    pub fault_count: u32,
    pub last_error: Option<String>,
    pub loaded_modules: HashMap<String, LuaValue>,
    pub loading_modules: Vec<String>,
    pub player_temp: HashMap<u32, HashMap<String, StoreValue>>,
}

/// Centralny host skryptów Lua osadzony w `ServerCore`.
pub struct ScriptHost {
    next_owner_id: u32,
    pub plugins: Vec<ScriptPlugin>,
    pub scheduler: ScriptScheduler,
    pub store: ScriptStore,
    pub profiler: ScriptProfiler,
    pub test_state: Option<HeadlessTestState>,
    pub data_dir: Option<PathBuf>,
    gc_counter: u64,
}

impl Default for ScriptHost {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ScriptHost {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            // DLACZEGO: 100+ unika kolizji z `OwnerId::CORE` (0) oraz ręcznie nadawanymi ID w testach natywnych.
            next_owner_id: 100,
            plugins: Vec::new(),
            scheduler: ScriptScheduler::new(),
            store: ScriptStore::default(),
            profiler: ScriptProfiler::new(),
            test_state: None,
            data_dir,
            gc_counter: 0,
        }
    }

    fn alloc_owner(&mut self) -> OwnerId {
        let id = self.next_owner_id.max(100);
        self.next_owner_id = id.wrapping_add(1).max(100);
        OwnerId(id)
    }

    pub fn find_idx_by_owner(&self, owner: OwnerId) -> Option<usize> {
        self.plugins.iter().position(|p| p.owner == owner)
    }

    pub fn find_idx_by_id(&self, id: &str) -> Option<usize> {
        self.plugins
            .iter()
            .position(|p| p.manifest.id.eq_ignore_ascii_case(id))
    }

    pub fn has_event_waiters(&self) -> bool {
        self.scheduler.has_event_waiters()
    }

    pub fn clear_player_temp(&mut self, player_id: u32) {
        for p in &mut self.plugins {
            p.player_temp.remove(&player_id);
        }
    }

    pub fn clear_player_waiters_and_temp(
        mut host: Box<Self>,
        core: &mut ServerCore,
        player_id: u32,
    ) -> Box<Self> {
        host.clear_player_temp(player_id);
        if !host.scheduler.has_dialog_waiters() {
            return host;
        }
        let waiters = host.scheduler.take_player_dialog_waiters(player_id);
        for (owner, thread) in waiters {
            host = resume_thread_with_vals(host, core, owner, thread, vec![LuaValue::Nil]);
        }
        host
    }

    /// Budzi korutyny oczekujące w `task.wait_dialog` po wyborze opcji, zamknięciu lub nadpisaniu modalu.
    pub fn wake_dialog_waiters(
        mut host: Box<Self>,
        core: &mut ServerCore,
        player_id: u32,
        modal_id: &str,
        choice_id: Option<String>,
    ) -> Box<Self> {
        if !host.scheduler.has_dialog_waiters() {
            return host;
        }
        let waiters = host.scheduler.take_dialog_waiters(player_id, modal_id);
        let ret_val = choice_id.map(LuaValue::Str).unwrap_or(LuaValue::Nil);
        for (owner, thread) in waiters {
            let pid = host
                .find_idx_by_owner(owner)
                .map(|i| host.plugins[i].manifest.id.clone());
            let t0 = ScriptProfiler::now_secs();
            host = resume_thread_with_vals(host, core, owner, thread, vec![ret_val.clone()]);
            if let Some(pid) = pid {
                host.profiler.record_duration(&pid, "wait_dialog", t0);
            }
        }
        host
    }

    pub fn save_stores(&mut self) -> Result<usize, String> {
        let Some(dir) = self.data_dir.clone() else {
            return Ok(0);
        };
        self.store.save_dirty_to_dir(&dir)
    }

    pub fn list_summaries(&self) -> Vec<PluginSummary> {
        self.plugins
            .iter()
            .map(|p| self.build_summary(p))
            .collect()
    }

    pub fn plugin_info(&self, id: &str) -> Option<PluginSummary> {
        let idx = self.find_idx_by_id(id)?;
        Some(self.build_summary(&self.plugins[idx]))
    }

    fn build_summary(&self, p: &ScriptPlugin) -> PluginSummary {
        let (active_timers, active_coros) = self.scheduler.counts_for_owner(p.owner);
        PluginSummary {
            id: p.manifest.id.clone(),
            name: p.manifest.name.clone(),
            version: p.manifest.version.clone(),
            author: p.manifest.author.clone(),
            description: p.manifest.description.clone(),
            kind: p.manifest.kind,
            status: p.status,
            fault_count: p.fault_count,
            last_error: p.last_error.clone(),
            memory_bytes: p.vm.memory_bytes,
            memory_limit: p.vm.memory_limit,
            active_timers,
            active_coros,
        }
    }

    /// Ładuje (lub przeładowuje) pakiet skryptowy na `ServerCore` i uruchamia jego `init.lua`.
    pub fn load_package(
        mut host: Box<Self>,
        core: &mut ServerCore,
        pkg: ScriptPackage,
    ) -> (Box<Self>, Result<String, String>) {
        let id = pkg.manifest.id.clone();
        if let Some(old_idx) = host.find_idx_by_id(&id) {
            let old_owner = host.plugins[old_idx].owner;
            core.api_remove_owner(old_owner);
            host.scheduler.remove_by_owner(old_owner);
            host.plugins.remove(old_idx);
        }

        if let Some(dir) = host.data_dir.clone() {
            let _ = host.store.load_plugin_from_dir(&dir, &id);
        }

        let entry_src = match pkg.entry_source() {
            Ok(s) => s.to_string(),
            Err(e) => return (host, Err(e)),
        };

        let mut vm = LuaVm::new(pkg.manifest.limits.memory_limit_bytes);
        vm.sim_time = core.sim_time;
        let metatables = match install_host_api(&mut vm) {
            Ok(mt) => mt,
            Err(e) => return (host, Err(e.to_string())),
        };
        if host.test_state.is_some() {
            if let Err(e) = install_test_api(&mut vm) {
                return (host, Err(e.to_string()));
            }
        }
        if let Some(src_dir) = pkg.source_dir.as_ref() {
            let schem_dir = src_dir.join("schematics");
            if schem_dir.is_dir() {
                core.worlds.add_schematic_dir(schem_dir);
            }
        }
        let entry_closure = match vm.load_chunk(&pkg.manifest.entry, &entry_src) {
            Ok(c) => c,
            Err(e) => return (host, Err(e.to_string())),
        };
        let init_tid = match vm.spawn_thread(entry_closure, Vec::new()) {
            Ok(t) => t,
            Err(e) => return (host, Err(e.to_string())),
        };

        let owner = host.alloc_owner();
        let fuel = pkg.manifest.limits.instruction_fuel.saturating_mul(2);
        let plugin = ScriptPlugin {
            manifest: pkg.manifest.clone(),
            package: pkg,
            owner,
            vm,
            metatables,
            status: PluginStatus::Active,
            fault_count: 0,
            last_error: None,
            loaded_modules: HashMap::new(),
            loading_modules: Vec::new(),
            player_temp: HashMap::new(),
        };
        host.plugins.push(plugin);

        let t0 = ScriptProfiler::now_secs();
        let (mut host, res) = run_thread_trampoline(core, host, owner, init_tid, fuel);
        host.profiler.record_duration(&id, "init", t0);
        match res {
            Ok(_) => {
                core.emit(ServerOutgoing::ConsoleLog(format!(
                    "[SCRIPT] Loaded '{}' successfully.",
                    id
                )));
                (host, Ok(id))
            }
            Err(err) => {
                // W razie błędu inicjalizacji posprzątaj częściowo zarejestrowane zasoby
                core.api_remove_owner(owner);
                host.scheduler.remove_by_owner(owner);
                if let Some(idx) = host.find_idx_by_owner(owner) {
                    host.plugins[idx].status = PluginStatus::Suspended;
                    host.plugins[idx].last_error = Some(err.to_string());
                }
                (host, Err(err.to_string()))
            }
        }
    }

    /// Przeładowuje plugin o podanym `id`, zachowując jego trwałe dane w `ScriptStore`.
    pub fn reload_plugin(
        mut host: Box<Self>,
        core: &mut ServerCore,
        id: &str,
    ) -> (Box<Self>, Result<String, String>) {
        let Some(idx) = host.find_idx_by_id(id) else {
            return (host, Err(format!("script '{}' is not loaded", id)));
        };
        let pkg = if let Some(dir) = host.plugins[idx].package.source_dir.clone() {
            let kind = host.plugins[idx].manifest.kind;
            match load_package_from_dir(&dir, kind) {
                Ok(p) => p,
                Err(e) => return (host, Err(e)),
            }
        } else {
            host.plugins[idx].package.clone()
        };
        let _ = host.save_stores();
        Self::load_package(host, core, pkg)
    }

    /// Przeładowuje wszystkie załadowane pluginy (zachowując `ScriptStore`).
    pub fn reload_all(mut host: Box<Self>, core: &mut ServerCore) -> (Box<Self>, usize, Vec<String>) {
        let ids: Vec<String> = host.plugins.iter().map(|p| p.manifest.id.clone()).collect();
        let mut ok_count = 0usize;
        let mut errors = Vec::new();
        for id in ids {
            let (h2, res) = Self::reload_plugin(host, core, &id);
            host = h2;
            match res {
                Ok(_) => ok_count += 1,
                Err(e) => errors.push(format!("{}: {}", id, e)),
            }
        }
        (host, ok_count, errors)
    }

    /// Włącza lub wyłącza plugin (wyłączenie usuwa jego listenery/komendy/timery/regiony).
    pub fn set_enabled(
        mut host: Box<Self>,
        core: &mut ServerCore,
        id: &str,
        enabled: bool,
    ) -> (Box<Self>, Result<(), String>) {
        let Some(idx) = host.find_idx_by_id(id) else {
            return (host, Err(format!("script '{}' is not loaded", id)));
        };
        if !enabled {
            let owner = host.plugins[idx].owner;
            core.api_remove_owner(owner);
            host.scheduler.remove_by_owner(owner);
            host.plugins[idx].status = PluginStatus::Disabled;
            return (host, Ok(()));
        }
        let pkg = host.plugins[idx].package.clone();
        let (h2, res) = Self::load_package(host, core, pkg);
        (h2, res.map(|_| ()))
    }

    /// Ładuje wszystkie pluginy z `plugins/` oraz opcjonalny aktywny tryb z `gamemodes/<name>`.
    pub fn load_from_disk_dirs(
        mut host: Box<Self>,
        core: &mut ServerCore,
        plugins_dir: &Path,
        gamemodes_dir: &Path,
        active_gamemode: &str,
    ) -> (Box<Self>, Vec<String>) {
        let mut errors = Vec::new();
        let global_schems = Path::new("schematics");
        if global_schems.is_dir() {
            core.worlds.add_schematic_dir(global_schems.to_path_buf());
        }
        if !active_gamemode.trim().is_empty() {
            let gm_dir = gamemodes_dir.join(active_gamemode.trim());
            match load_package_from_dir(&gm_dir, ScriptKind::Gamemode) {
                Ok(pkg) => {
                    let (h2, res) = Self::load_package(host, core, pkg);
                    host = h2;
                    if let Err(e) = res {
                        errors.push(format!("gamemode '{}': {}", active_gamemode, e));
                    }
                }
                Err(e) => errors.push(format!("gamemode '{}': {}", active_gamemode, e)),
            }
        }
        for item in discover_plugins_in_dir(plugins_dir) {
            match item {
                Ok(pkg) => {
                    let pid = pkg.manifest.id.clone();
                    let (h2, res) = Self::load_package(host, core, pkg);
                    host = h2;
                    if let Err(e) = res {
                        errors.push(format!("plugin '{}': {}", pid, e));
                    }
                }
                Err(e) => errors.push(e),
            }
        }
        (host, errors)
    }

    /// Ładuje skrypty z katalogu zapisu Singleplayer (`saves/slot_X/`) oraz konfiguruje `script_data/` i `schematics/`.
    pub fn load_from_save_slot_dir(
        mut host: Box<Self>,
        core: &mut ServerCore,
        slot_dir: &Path,
    ) -> (Box<Self>, Vec<String>) {
        let mut errors = Vec::new();
        if !slot_dir.is_dir() {
            return (host, errors);
        }
        host.data_dir = Some(slot_dir.join("script_data"));
        let schems_dir = slot_dir.join("schematics");
        if schems_dir.is_dir() {
            core.worlds.add_schematic_dir(schems_dir);
        }
        for item in load_save_slot_packages(slot_dir) {
            match item {
                Ok(pkg) => {
                    let pid = pkg.manifest.id.clone();
                    let (h2, res) = Self::load_package(host, core, pkg);
                    host = h2;
                    if let Err(e) = res {
                        errors.push(format!("save script '{}': {}", pid, e));
                    }
                }
                Err(e) => errors.push(e),
            }
        }
        (host, errors)
    }

    /// Wykonuje gotowe timery oraz wybudzone korutyny w bieżącym ticku serwera.
    pub fn tick_scripts(mut host: Box<Self>, core: &mut ServerCore) -> Box<Self> {
        let due = host
            .scheduler
            .collect_due(core.sim_time, core.api.tick_counter);
        for work in due {
            match work {
                DueWork::Timer {
                    owner,
                    callback_pin,
                    one_shot,
                } => {
                    let pid = host
                        .find_idx_by_owner(owner)
                        .map(|i| host.plugins[i].manifest.id.clone());
                    let t0 = ScriptProfiler::now_secs();
                    host = invoke_pinned_fn(core, host, owner, callback_pin, Vec::new(), one_shot);
                    if let Some(pid) = pid {
                        host.profiler.record_duration(&pid, "timer", t0);
                    }
                }
                DueWork::ResumeCoro {
                    owner,
                    thread,
                    timed_out,
                } => {
                    let Some(idx) = host.find_idx_by_owner(owner) else {
                        continue;
                    };
                    if host.plugins[idx].status != PluginStatus::Active {
                        continue;
                    }
                    let pid = host.plugins[idx].manifest.id.clone();
                    let fuel = host.plugins[idx].manifest.limits.instruction_fuel;
                    let wake_vals = if timed_out {
                        vec![LuaValue::Nil]
                    } else {
                        Vec::new()
                    };
                    if host.plugins[idx]
                        .vm
                        .resume_host_call(thread, Ok(wake_vals))
                        .is_ok()
                    {
                        let t0 = ScriptProfiler::now_secs();
                        let (mut h2, _) = run_thread_trampoline(core, host, owner, thread, fuel);
                        h2.profiler.record_duration(&pid, "coro", t0);
                        host = h2;
                    }
                }
            }
        }

        host.gc_counter = host.gc_counter.wrapping_add(1);
        if host.gc_counter % 200 == 0 {
            for p in &mut host.plugins {
                if p.status == PluginStatus::Active {
                    p.vm.collect_garbage();
                }
            }
        }
        host
    }

    /// Budzi korutyny zawieszone na `task.wait_event(name, timeout)` pasujące do `ev`.
    pub fn notify_event_waiters(
        mut host: Box<Self>,
        core: &mut ServerCore,
        ev: &ServerEvent,
    ) -> Box<Self> {
        if !host.scheduler.has_event_waiters() {
            return host;
        }
        let mut names = vec![match ev {
            ServerEvent::ScriptModalAction(e) if e.action_kind == 1 => "ui.modal_close".to_string(),
            _ => event_kind_to_name(ev.kind()).to_string(),
        }];
        if let ServerEvent::Custom(ce) = ev {
            names.push(ce.name.clone());
        }
        for name in names {
            let waiters = host.scheduler.take_event_waiters(&name);
            for (owner, thread) in waiters {
                let Some(idx) = host.find_idx_by_owner(owner) else {
                    continue;
                };
                if host.plugins[idx].status != PluginStatus::Active {
                    continue;
                }
                let pid = host.plugins[idx].manifest.id.clone();
                let fuel = host.plugins[idx].manifest.limits.instruction_fuel;
                let mts = host.plugins[idx].metatables;
                let ev_val = match event_to_lua_table(&mut host.plugins[idx].vm, core, mts, ev) {
                    Ok(tid) => LuaValue::Table(tid),
                    Err(_) => LuaValue::Nil,
                };
                if host.plugins[idx]
                    .vm
                    .resume_host_call(thread, Ok(vec![ev_val]))
                    .is_ok()
                {
                    let t0 = ScriptProfiler::now_secs();
                    let (mut h2, _) = run_thread_trampoline(core, host, owner, thread, fuel);
                    h2.profiler
                        .record_duration(&pid, &format!("wait_event:{name}"), t0);
                    host = h2;
                }
            }
        }
        host
    }
}

fn resume_thread_with_vals(
    mut host: Box<ScriptHost>,
    core: &mut ServerCore,
    owner: OwnerId,
    thread: ThreadId,
    vals: Vec<LuaValue>,
) -> Box<ScriptHost> {
    let Some(idx) = host.find_idx_by_owner(owner) else {
        return host;
    };
    if host.plugins[idx].status != PluginStatus::Active {
        return host;
    }
    let fuel = host.plugins[idx].manifest.limits.instruction_fuel;
    if host.plugins[idx]
        .vm
        .resume_host_call(thread, Ok(vals))
        .is_ok()
    {
        let (h2, _) = run_thread_trampoline(core, host, owner, thread, fuel);
        host = h2;
    }
    host
}

/// Wywoływane przez closure zarejestrowane w `EventBus`: odpala callback Lua i przepisuje mutacje zdarzenia.
pub fn dispatch_lua_listener(
    core: &mut ServerCore,
    owner: OwnerId,
    pin_id: u64,
    ev: &mut ServerEvent,
) {
    let Some(mut host) = core.scripts.take() else {
        return;
    };
    let Some(idx) = host.find_idx_by_owner(owner) else {
        core.scripts = Some(host);
        return;
    };
    if host.plugins[idx].status != PluginStatus::Active {
        core.scripts = Some(host);
        return;
    }

    let pid = host.plugins[idx].manifest.id.clone();
    let ev_name = match ev {
        ServerEvent::Custom(ce) => format!("event:{}", ce.name),
        _ => format!("event:{}", event_kind_to_name(ev.kind())),
    };
    let t0 = ScriptProfiler::now_secs();
    let mts = host.plugins[idx].metatables;
    let ev_tbl = match event_to_lua_table(&mut host.plugins[idx].vm, core, mts, ev) {
        Ok(t) => t,
        Err(err) => {
            record_fault(core, &mut host, owner, &err);
            core.scripts = Some(host);
            return;
        }
    };
    let ev_pin = host.plugins[idx].vm.pin_value(LuaValue::Table(ev_tbl));
    host = invoke_pinned_fn(core, host, owner, pin_id, vec![LuaValue::Table(ev_tbl)], false);

    if let Some(idx2) = host.find_idx_by_owner(owner) {
        apply_lua_event_mutations(&host.plugins[idx2].vm, ev_tbl, ev);
        host.plugins[idx2].vm.unpin_value(ev_pin);
    }
    host.profiler.record_duration(&pid, &ev_name, t0);
    core.scripts = Some(host);
}

/// Wywoływane przez closure zarejestrowane w `ScriptCommandRegistry`: uruchamia handler komendy Lua.
pub fn dispatch_lua_command(
    core: &mut ServerCore,
    owner: OwnerId,
    pin_id: u64,
    ctx: &ScriptCommandContext,
) {
    let Some(mut host) = core.scripts.take() else {
        return;
    };
    let Some(idx) = host.find_idx_by_owner(owner) else {
        core.scripts = Some(host);
        return;
    };
    if host.plugins[idx].status != PluginStatus::Active {
        core.scripts = Some(host);
        return;
    }

    let pid = host.plugins[idx].manifest.id.clone();
    let cmd_cat = format!("cmd:/{}", ctx.command);
    let t0 = ScriptProfiler::now_secs();
    let ctx_val = {
        let plugin = &mut host.plugins[idx];
        let mt = plugin.metatables.player_mt;
        build_command_ctx_table(&mut plugin.vm, core, mt, ctx)
    };
    let Ok(ctx_tbl) = ctx_val else {
        core.scripts = Some(host);
        return;
    };
    host = invoke_pinned_fn(core, host, owner, pin_id, vec![LuaValue::Table(ctx_tbl)], false);
    host.profiler.record_duration(&pid, &cmd_cat, t0);
    core.scripts = Some(host);
}

fn build_command_ctx_table(
    vm: &mut LuaVm,
    core: &ServerCore,
    player_mt: super::lua::TableId,
    ctx: &ScriptCommandContext,
) -> Result<super::lua::TableId, LuaError> {
    let t = vm.new_table()?;
    vm.table_set_str(t, "sender_name", LuaValue::Str(ctx.sender_name.clone()))?;
    vm.table_set_str(t, "command", LuaValue::Str(ctx.command.clone()))?;
    vm.table_set_str(
        t,
        "permission_level",
        LuaValue::Int(ctx.permission_level.to_u8() as i64),
    )?;
    if let Some(pid) = ctx.sender_id {
        vm.table_set_str(t, "sender_id", LuaValue::Int(pid as i64))?;
        let ph = build_player_handle(vm, core, player_mt, pid)?;
        vm.table_set_str(t, "player", ph)?;
    }
    let args_tbl = vm.new_table()?;
    for (i, a) in ctx.args.iter().enumerate() {
        vm.table_set(args_tbl, LuaValue::Int((i + 1) as i64), LuaValue::Str(a.clone()))?;
    }
    vm.table_set_str(t, "args", LuaValue::Table(args_tbl))?;
    Ok(t)
}

fn invoke_pinned_fn(
    core: &mut ServerCore,
    mut host: Box<ScriptHost>,
    owner: OwnerId,
    pin_id: u64,
    args: Vec<LuaValue>,
    unpin_after: bool,
) -> Box<ScriptHost> {
    let Some(idx) = host.find_idx_by_owner(owner) else {
        return host;
    };
    if host.plugins[idx].status != PluginStatus::Active {
        return host;
    }
    let Some(LuaValue::Closure(cid)) = host.plugins[idx].vm.get_pinned(pin_id) else {
        return host;
    };
    if unpin_after {
        host.plugins[idx].vm.unpin_value(pin_id);
    }
    let fuel = host.plugins[idx].manifest.limits.instruction_fuel;
    let tid = match host.plugins[idx].vm.spawn_thread(cid, args) {
        Ok(t) => t,
        Err(err) => {
            record_fault(core, &mut host, owner, &err);
            return host;
        }
    };
    let (host, _) = run_thread_trampoline(core, host, owner, tid, fuel);
    host
}

/// Bezstosowa trampolina: wykonuje wątek Lua, obsługuje `HostCall` oraz bezpiecznie re-montuje `host`
/// w `core.scripts` dla wywołań re-entrancyjnych (`events.emit`, `server.execute`, `p:damage`).
fn run_thread_trampoline(
    core: &mut ServerCore,
    mut host: Box<ScriptHost>,
    owner: OwnerId,
    tid: ThreadId,
    fuel_budget: u64,
) -> (Box<ScriptHost>, Result<Vec<LuaValue>, LuaError>) {
    let mut fuel = fuel_budget;
    loop {
        let Some(idx) = host.find_idx_by_owner(owner) else {
            return (host, Ok(Vec::new()));
        };
        if host.plugins[idx].status != PluginStatus::Active {
            return (host, Ok(Vec::new()));
        }
        host.plugins[idx].vm.sim_time = core.sim_time;
        let step = host.plugins[idx].vm.step(tid, &mut fuel);

        match step {
            Ok(VmStep::Returned(vals)) => {
                host.plugins[idx].fault_count = 0;
                return (host, Ok(vals));
            }
            Ok(VmStep::Yielded(_)) => {
                return (host, Ok(Vec::new()));
            }
            Ok(VmStep::OutOfFuel) => {
                host.plugins[idx].vm.kill_thread(tid);
                record_fault(core, &mut host, owner, &LuaError::OutOfFuel);
                return (host, Err(LuaError::OutOfFuel));
            }
            Err(err) => {
                host.plugins[idx].vm.kill_thread(tid);
                record_fault(core, &mut host, owner, &err);
                return (host, Err(err));
            }
            Ok(VmStep::HostCall { fn_id, args }) => {
                let action_res = {
                    let ScriptHost {
                        plugins,
                        scheduler,
                        store,
                        test_state,
                        ..
                    } = &mut *host;
                    dispatch_host_call(
                        core,
                        &mut plugins[idx],
                        scheduler,
                        store,
                        test_state.as_mut(),
                        owner,
                        fn_id,
                        args,
                    )
                };
                match action_res {
                    Ok(HostAction::Return(vals)) => {
                        if let Err(err) = host.plugins[idx].vm.resume_host_call(tid, Ok(vals)) {
                            record_fault(core, &mut host, owner, &err);
                            return (host, Err(err));
                        }
                    }
                    Ok(HostAction::ParkThread(cond)) => {
                        host.scheduler.park_coro(owner, tid, cond);
                        return (host, Ok(Vec::new()));
                    }
                    Ok(HostAction::SpawnThread { child, return_val }) => {
                        if let Err(err) = host.plugins[idx].vm.resume_host_call(tid, Ok(return_val)) {
                            record_fault(core, &mut host, owner, &err);
                            return (host, Err(err));
                        }
                        let slice = fuel.min(50_000);
                        let (h2, _) = run_thread_trampoline(core, host, owner, child, slice);
                        host = h2;
                    }
                    Ok(HostAction::WakeDialogWaiters {
                        player_id,
                        modal_id,
                        choice_id,
                        return_val,
                    }) => {
                        host = ScriptHost::wake_dialog_waiters(host, core, player_id, &modal_id, choice_id);
                        if let Some(i2) = host.find_idx_by_owner(owner) {
                            if let Err(err) = host.plugins[i2].vm.resume_host_call(tid, Ok(return_val)) {
                                record_fault(core, &mut host, owner, &err);
                                return (host, Err(err));
                            }
                        }
                    }
                    Ok(HostAction::RunModule {
                        module_name,
                        closure,
                    }) => {
                        let mod_tid = match host.plugins[idx].vm.spawn_thread(closure, Vec::new()) {
                            Ok(t) => t,
                            Err(err) => {
                                let _ = host.plugins[idx].vm.resume_host_call(tid, Err(err));
                                continue;
                            }
                        };
                        let (mut h2, mod_res) = run_thread_trampoline(core, host, owner, mod_tid, fuel);
                        if let Some(i2) = h2.find_idx_by_owner(owner) {
                            h2.plugins[i2].loading_modules.retain(|m| m != &module_name);
                            let resume_res = match mod_res {
                                Ok(vals) => {
                                    let exported = vals.into_iter().next().unwrap_or(LuaValue::Bool(true));
                                    h2.plugins[i2]
                                        .loaded_modules
                                        .insert(module_name, exported.clone());
                                    Ok(vec![exported])
                                }
                                Err(err) => Err(err),
                            };
                            if let Err(err) = h2.plugins[i2].vm.resume_host_call(tid, resume_res) {
                                record_fault(core, &mut h2, owner, &err);
                                return (h2, Err(err));
                            }
                        }
                        host = h2;
                    }
                    Ok(HostAction::ReentrantEmitCustom { name, payload }) => {
                        // DLACZEGO: Przywracamy `host` do `core.scripts`, aby re-entrancyjne zdarzenie
                        // mogło wywołać inne listenery Lua (ograniczone przez `MAX_SCRIPT_DEPTH`).
                        core.scripts = Some(host);
                        let ok = core.api_emit_custom(name, payload);
                        host = core.scripts.take().expect("script host must stay mounted");
                        if let Some(i2) = host.find_idx_by_owner(owner) {
                            let _ = host.plugins[i2]
                                .vm
                                .resume_host_call(tid, Ok(vec![LuaValue::Bool(ok)]));
                        }
                    }
                    Ok(HostAction::ReentrantExecuteCommand { sender_id, line }) => {
                        core.scripts = Some(host);
                        core.execute_command(sender_id, &line);
                        host = core.scripts.take().expect("script host must stay mounted");
                        if let Some(i2) = host.find_idx_by_owner(owner) {
                            let _ = host.plugins[i2]
                                .vm
                                .resume_host_call(tid, Ok(vec![LuaValue::Bool(true)]));
                        }
                    }
                    Ok(HostAction::ReentrantDamagePlayer {
                        victim_id,
                        attacker_id,
                        amount,
                        kx,
                        kz,
                    }) => {
                        core.scripts = Some(host);
                        let applied = core.apply_player_damage(
                            victim_id,
                            attacker_id,
                            amount,
                            kx,
                            kz,
                            DeathCause::Unknown,
                            None,
                        );
                        host = core.scripts.take().expect("script host must stay mounted");
                        if let Some(i2) = host.find_idx_by_owner(owner) {
                            let _ = host.plugins[i2]
                                .vm
                                .resume_host_call(tid, Ok(vec![LuaValue::Bool(applied)]));
                        }
                    }
                    Ok(HostAction::ReentrantTestOp(op)) => {
                        let (mut h2, res) = execute_test_op(core, host, owner, op);
                        if let Some(i2) = h2.find_idx_by_owner(owner) {
                            if let Err(err) = h2.plugins[i2].vm.resume_host_call(tid, res) {
                                record_fault(core, &mut h2, owner, &err);
                                return (h2, Err(err));
                            }
                        }
                        host = h2;
                    }
                    Err(err) => {
                        if let Err(unhandled) = host.plugins[idx].vm.resume_host_call(tid, Err(err)) {
                            record_fault(core, &mut host, owner, &unhandled);
                            return (host, Err(unhandled));
                        }
                    }
                }
            }
        }
    }
}

fn record_fault(core: &mut ServerCore, host: &mut ScriptHost, owner: OwnerId, err: &LuaError) {
    let Some(idx) = host.find_idx_by_owner(owner) else {
        return;
    };
    let plugin = &mut host.plugins[idx];
    plugin.fault_count = plugin.fault_count.saturating_add(1);
    plugin.last_error = Some(err.to_string());
    let id = plugin.manifest.id.clone();
    let faults = plugin.fault_count;
    let max_faults = plugin.manifest.limits.max_consecutive_faults;

    core.emit(ServerOutgoing::ConsoleLog(format!(
        "[SCRIPT:{}] Error ({}/{}): {}",
        id, faults, max_faults, err
    )));

    if faults >= max_faults {
        plugin.status = PluginStatus::Suspended;
        core.api_remove_owner(owner);
        host.scheduler.remove_by_owner(owner);
        core.emit(ServerOutgoing::ConsoleLog(format!(
            "[SCRIPT:{}] Auto-suspended after {} consecutive faults.",
            id, faults
        )));
    }
}
