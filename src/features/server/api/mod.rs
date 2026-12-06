//! Natywne API serwerowe (`ServerApiState`): szyna zdarzeń `EventBus`, regiony `RegionManager` i komendy `ScriptCommandRegistry`.
//! Niezależne od konkretnego VM (Lua/WASM) oraz całkowicie wolne od platformowego `#[cfg]`.

mod commands_script;
mod event_bus;
mod events;
mod holograms;
mod item_meta;
mod regions;
mod teams;
#[cfg(test)]
mod tests;
mod types;
mod ui_state;

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::math::{IVec3, Vec3};
use crate::features::net::protocol::{HudOverlayOp, ServerPacket};
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};

pub use commands_script::{ScriptCommandContext, ScriptCommandDef, ScriptCommandHandler, ScriptCommandRegistry};
pub use event_bus::{EventBus, EventCallback};
pub use events::{
    BlockBreakEvent, BlockInteractEvent, BlockPlaceEvent, CustomScriptEvent, EntityDamageEvent,
    EntityDeathEvent, EntityInteractEvent, EntitySpawnEvent, EventKind, ItemUseEvent,
    PlayerChatEvent, PlayerCommandEvent, PlayerDamageEvent, PlayerDeathEvent, PlayerJoinEvent,
    PlayerMoveBlockEvent, PlayerQuitEvent, PlayerRegionEvent, PlayerRespawnEvent,
    ScriptModalActionEvent, ServerEvent, ServerTickEvent,
};
pub use holograms::{HologramManager, ManagedHologram};
pub use item_meta::ItemMetaStore;
pub use regions::{Region, RegionManager};
pub use teams::{TeamDef, TeamManager};
pub use types::{
    EventPriority, ListenerHandle, OwnerId, RegionFlags, RegionShape, MAX_SCRIPT_DEPTH,
};
pub use ui_state::{ActivePlayerModal, OpenModalKind, UiStateManager};

/// Zbiorczy stan natywnego API serwera osadzony bezpośrednio w `ServerCore`.
#[derive(Default)]
pub struct ServerApiState {
    pub events: EventBus,
    pub regions: RegionManager,
    pub commands: ScriptCommandRegistry,
    pub item_meta: ItemMetaStore,
    pub teams: TeamManager,
    pub ui: UiStateManager,
    pub holograms: HologramManager,
    pub tick_counter: u64,
    pub(super) player_last_block: HashMap<u32, (DimensionId, IVec3)>,
}

impl ServerApiState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Usuwa wszystkie zasoby (listenery, regiony, komendy, drużyny, item_meta) przypisane do danego `OwnerId`.
    /// Zwraca krotkę `(listeners_removed, regions_removed, commands_removed)`.
    pub fn remove_owner(&mut self, owner: OwnerId) -> (usize, usize, usize) {
        let listeners = self.events.remove_by_owner(owner);
        let regions = self.regions.remove_by_owner(owner);
        let commands = self.commands.remove_by_owner(owner);
        let _ = self.teams.remove_by_owner(owner);
        let _ = self.item_meta.remove_by_owner(owner);
        let _ = self.holograms.remove_by_owner(owner);
        (listeners, regions, commands)
    }

    /// Czyści stan śledzenia gracza (ostatni blok, regiony, drużyna, otwarte UI) po rozłączeniu.
    pub fn on_player_disconnect(&mut self, player_id: u32) {
        self.player_last_block.remove(&player_id);
        self.regions.clear_player(player_id);
        self.teams.clear_player(player_id);
        self.ui.clear_player(player_id);
    }
}

impl ServerCore {
    /// Emituje zdarzenie przez `EventBus` z ochroną przed nieskończoną rekurencją (`MAX_SCRIPT_DEPTH`).
    /// Zwraca `true`, jeśli zdarzenie NIE zostało anulowane; `false` gdy `event.is_cancelled() == true`.
    pub fn dispatch_event(&mut self, event: &mut ServerEvent) -> bool {
        let kind = event.kind();
        let has_listeners = self.api.events.has_listeners(kind);
        let has_waiters = self
            .scripts
            .as_ref()
            .is_some_and(|host| host.has_event_waiters());
        if !has_listeners && !has_waiters {
            return !event.is_cancelled();
        }
        if self.api_call_depth >= MAX_SCRIPT_DEPTH {
            crate::server_warn!(
                "[API] Max script re-entrancy depth ({}) reached while dispatching {:?}",
                MAX_SCRIPT_DEPTH,
                kind
            );
            return !event.is_cancelled();
        }

        if has_listeners {
            let snapshot = self.api.events.snapshot_for_dispatch(kind);
            self.api_call_depth += 1;
            for entry in snapshot {
                if entry.ignore_cancelled && event.is_cancelled() {
                    continue;
                }
                if entry.once {
                    self.api.events.off(entry.handle);
                }
                if entry.priority == EventPriority::Monitor {
                    // DLACZEGO: Priority `Monitor` jest z definicji tylko do odczytu — przekazujemy
                    // klon zdarzenia, aby żaden monitorujący plugin nie mógł zmienić wyniku ani anulowania.
                    let mut readonly_copy = event.clone();
                    (entry.callback)(self, &mut readonly_copy);
                } else {
                    (entry.callback)(self, event);
                }
            }
            self.api_call_depth = self.api_call_depth.saturating_sub(1);
        }

        if self
            .scripts
            .as_ref()
            .is_some_and(|host| host.has_event_waiters())
        {
            if let Some(host) = self.scripts.take() {
                self.api_call_depth += 1;
                let host =
                    crate::features::scripting::ScriptHost::notify_event_waiters(host, self, event);
                self.api_call_depth = self.api_call_depth.saturating_sub(1);
                self.scripts = Some(host);
            }
        }
        !event.is_cancelled()
    }

    /// Rejestruje stały listener zdarzenia na `ServerCore`.
    pub fn api_on<F>(
        &mut self,
        owner: OwnerId,
        kind: EventKind,
        priority: EventPriority,
        ignore_cancelled: bool,
        callback: F,
    ) -> ListenerHandle
    where
        F: Fn(&mut ServerCore, &mut ServerEvent) + Send + Sync + 'static,
    {
        self.api
            .events
            .on(owner, kind, priority, ignore_cancelled, Arc::new(callback))
    }

    /// Rejestruje jednorazowy listener zdarzenia na `ServerCore`.
    pub fn api_once<F>(
        &mut self,
        owner: OwnerId,
        kind: EventKind,
        priority: EventPriority,
        ignore_cancelled: bool,
        callback: F,
    ) -> ListenerHandle
    where
        F: Fn(&mut ServerCore, &mut ServerEvent) + Send + Sync + 'static,
    {
        self.api
            .events
            .once(owner, kind, priority, ignore_cancelled, Arc::new(callback))
    }

    /// Wyrejestrowuje listener po uchwycie.
    pub fn api_off(&mut self, handle: ListenerHandle) -> bool {
        self.api.events.off(handle)
    }

    /// Rejestruje dynamiczną komendę serwera.
    pub fn api_register_command(&mut self, def: ScriptCommandDef) -> Result<(), &'static str> {
        self.api.commands.register(def)
    }

    /// Definiuje prostopadłościenny region z flagami.
    pub fn api_define_region_box(
        &mut self,
        owner: OwnerId,
        id: impl Into<String>,
        dimension: DimensionId,
        a: IVec3,
        b: IVec3,
        flags: RegionFlags,
    ) {
        self.api.regions.define_box(owner, id, dimension, a, b, flags);
    }

    /// Definiuje sferyczny region z flagami.
    pub fn api_define_region_sphere(
        &mut self,
        owner: OwnerId,
        id: impl Into<String>,
        dimension: DimensionId,
        center: Vec3,
        radius: f32,
        flags: RegionFlags,
    ) {
        self.api
            .regions
            .define_sphere(owner, id, dimension, center, radius, flags);
    }

    /// Usuwa wszystkie listenery, regiony, komendy, drużyny oraz UI przypisane do danego `OwnerId`.
    pub fn api_remove_owner(&mut self, owner: OwnerId) -> (usize, usize, usize) {
        let (modals, sidebars, bossbars) = self.api.ui.remove_by_owner(owner);
        for (pid, modal_id) in modals {
            self.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::ScriptModalClose { modal_id },
            ));
        }
        for pid in sidebars {
            self.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::ClearSidebar,
                },
            ));
        }
        for (pid, bar_id) in bossbars {
            self.emit(ServerOutgoing::ToPlayer(
                pid,
                ServerPacket::HudOverlay {
                    op: HudOverlayOp::RemoveBossBar { bar_id },
                },
            ));
        }
        for wid in self.worlds.world_ids_by_owner(owner) {
            let _ = self.destroy_script_world(wid);
        }
        let _ = self.worlds.remove_snapshots_by_owner(owner);
        let _ = self.entities.remove_mobs_by_owner(owner.0);
        let counts = self.api.remove_owner(owner);
        self.flush_api_sync();
        counts
    }

    /// Nadaje graczowi impuls prędkości z kredytem anty-cheat (knockback grace).
    pub fn set_player_velocity(&mut self, player_id: u32, vx: f32, vy: f32, vz: f32) {
        if ![vx, vy, vz].iter().all(|v| v.is_finite()) {
            return;
        }
        let vx = vx.clamp(-64.0, 64.0);
        let vy = vy.clamp(-64.0, 64.0);
        let vz = vz.clamp(-64.0, 64.0);
        let horiz = (vx * vx + vz * vz).sqrt().clamp(2.0, 12.0);
        let vert = vy.abs().clamp(2.0, 8.0);
        self.grant_knockback_credit(player_id, horiz, vert);
        let extended_grace = self.sim_time + 1.5;
        if let Some(p) = self.players.get_mut(&player_id) {
            p.knockback_grace_until = p.knockback_grace_until.max(extended_grace);
        }
        self.emit(ServerOutgoing::ToPlayer(
            player_id,
            ServerPacket::PlayerVelocity { vx, vy, vz },
        ));
    }

    /// Wysyła oczekujące delty metadanych przedmiotów, drużyn i hologramów do podłączonych graczy.
    pub fn flush_api_sync(&mut self) {
        let dirty_metas = self.api.item_meta.take_dirty_entries();
        if !dirty_metas.is_empty() {
            self.emit(ServerOutgoing::Broadcast(ServerPacket::ItemMetaSync {
                entries: dirty_metas,
            }));
        }
        if self.api.teams.is_dirty() {
            self.api.teams.clear_dirty();
            let pkt = self.api.teams.to_sync_packet();
            self.emit(ServerOutgoing::Broadcast(pkt));
        }
        let dirty_holos = self.api.holograms.take_dirty_ops();
        if !dirty_holos.is_empty() {
            let mut by_world: HashMap<u16, Vec<crate::features::net::protocol::HologramOp>> =
                HashMap::new();
            for (wid, op) in dirty_holos {
                by_world.entry(wid).or_default().push(op);
            }
            let targets: Vec<(u32, u16)> = self
                .players
                .iter()
                .map(|(&pid, p)| (pid, p.world_id))
                .collect();
            for (pid, wid) in targets {
                if let Some(ops) = by_world.get(&wid) {
                    self.emit(ServerOutgoing::ToPlayer(
                        pid,
                        ServerPacket::HologramSync { ops: ops.clone() },
                    ));
                }
            }
        }
    }

    /// Emituje własne zdarzenie skryptowe `ServerEvent::Custom`. Zwraca `true` jeśli nie anulowane.
    pub fn api_emit_custom(
        &mut self,
        name: impl Into<String>,
        payload: impl Into<String>,
    ) -> bool {
        let mut event = ServerEvent::Custom(CustomScriptEvent {
            name: name.into(),
            payload: payload.into(),
            cancelled: false,
        });
        self.dispatch_event(&mut event)
    }
}
