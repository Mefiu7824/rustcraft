//! Szyna zdarzeń `EventBus` z priorytetami (`Lowest..Monitor`), flagą `ignore_cancelled`,
//! jednorazowymi listenerami `once` oraz czyszczeniem po `OwnerId`.

use std::collections::HashMap;
use std::sync::Arc;

use super::super::core::ServerCore;
use super::events::{EventKind, ServerEvent};
use super::types::{EventPriority, ListenerHandle, OwnerId};

/// Sygnatura natywnego callbacku zdarzenia wywoływanego na `ServerCore`.
pub type EventCallback = Arc<dyn Fn(&mut ServerCore, &mut ServerEvent) + Send + Sync>;

struct ListenerEntry {
    handle: ListenerHandle,
    owner: OwnerId,
    priority: EventPriority,
    ignore_cancelled: bool,
    once: bool,
    callback: EventCallback,
}

/// Migawka pojedynczego listenera wyekstrahowana do bezpiecznej re-entrantnej emisji.
pub(super) struct DispatchEntry {
    pub handle: ListenerHandle,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    pub once: bool,
    pub callback: EventCallback,
}

/// Centralny rejestr listenerów zdarzeń w `ServerCore`.
#[derive(Default)]
pub struct EventBus {
    next_handle: u64,
    listeners: HashMap<EventKind, Vec<ListenerEntry>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rejestruje stały listener dla wybranego `EventKind`.
    pub fn on(
        &mut self,
        owner: OwnerId,
        kind: EventKind,
        priority: EventPriority,
        ignore_cancelled: bool,
        callback: EventCallback,
    ) -> ListenerHandle {
        self.register(owner, kind, priority, ignore_cancelled, false, callback)
    }

    /// Rejestruje jednorazowy listener, który zostanie automatycznie usunięty po pierwszym wywołaniu.
    pub fn once(
        &mut self,
        owner: OwnerId,
        kind: EventKind,
        priority: EventPriority,
        ignore_cancelled: bool,
        callback: EventCallback,
    ) -> ListenerHandle {
        self.register(owner, kind, priority, ignore_cancelled, true, callback)
    }

    fn register(
        &mut self,
        owner: OwnerId,
        kind: EventKind,
        priority: EventPriority,
        ignore_cancelled: bool,
        once: bool,
        callback: EventCallback,
    ) -> ListenerHandle {
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        let handle = ListenerHandle(self.next_handle);
        let list = self.listeners.entry(kind).or_default();
        let entry = ListenerEntry {
            handle,
            owner,
            priority,
            ignore_cancelled,
            once,
            callback,
        };
        // DLACZEGO: Utrzymujemy deterministyczne sortowanie po `priority` (stabilne względem
        // kolejności rejestracji), dzięki czemu `snapshot_for_dispatch` nie musi sortować na każdym ticku.
        let insert_idx = list
            .iter()
            .position(|existing| existing.priority > priority)
            .unwrap_or(list.len());
        list.insert(insert_idx, entry);
        handle
    }

    /// Wyrejestrowuje pojedynczy listener na podstawie jego `ListenerHandle`.
    pub fn off(&mut self, handle: ListenerHandle) -> bool {
        for list in self.listeners.values_mut() {
            if let Some(pos) = list.iter().position(|e| e.handle == handle) {
                list.remove(pos);
                return true;
            }
        }
        false
    }

    /// Usuwa wszystkie listenery należące do danego `OwnerId`. Zwraca liczbę usuniętych wpisów.
    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let mut removed = 0usize;
        for list in self.listeners.values_mut() {
            let before = list.len();
            list.retain(|e| e.owner != owner);
            removed += before - list.len();
        }
        removed
    }

    /// Liczba aktywnych listenerów dla danego typu zdarzenia.
    pub fn listener_count(&self, kind: EventKind) -> usize {
        self.listeners.get(&kind).map_or(0, Vec::len)
    }

    /// Łączna liczba wszystkich zarejestrowanych listenerów.
    pub fn total_listeners(&self) -> usize {
        self.listeners.values().map(Vec::len).sum()
    }

    /// Szybkie sprawdzenie, czy dla danego zdarzenia istnieje jakikolwiek listener (zero alokacji w hot-path).
    #[inline]
    pub fn has_listeners(&self, kind: EventKind) -> bool {
        self.listeners.get(&kind).is_some_and(|v| !v.is_empty())
    }

    /// Klonuje uchwyty `Arc` callbacków, aby `ServerCore` mógł wywoływać je bez pożyczania `EventBus`.
    pub(super) fn snapshot_for_dispatch(&self, kind: EventKind) -> Vec<DispatchEntry> {
        let Some(list) = self.listeners.get(&kind) else {
            return Vec::new();
        };
        list.iter()
            .map(|e| DispatchEntry {
                handle: e.handle,
                priority: e.priority,
                ignore_cancelled: e.ignore_cancelled,
                once: e.once,
                callback: Arc::clone(&e.callback),
            })
            .collect()
    }
}
