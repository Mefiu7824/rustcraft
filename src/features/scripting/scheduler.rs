//! Deterministyczny harmonogram timerów (`task.after`, `task.every`, `task.after_ticks`)
//! oraz zawieszonych korutyn (`task.wait`, `task.wait_ticks`, `task.wait_event`), oparty wyłącznie
//! na czasie symulacji (`sim_time`, `tick_counter`) i powiązany z `OwnerId` dla czystego unloadu.

use crate::features::server::api::OwnerId;

use super::lua::ThreadId;

/// Uchwyt zaplanowanego zadania (`task.after` / `task.every` / `task.after_ticks`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TaskHandle(pub u64);

#[derive(Clone, Debug)]
enum TimerTrigger {
    SimTime { fire_at: f64, repeat_secs: Option<f64> },
    Tick { fire_at_tick: u64 },
}

#[derive(Clone, Debug)]
struct ScheduledTimer {
    handle: TaskHandle,
    owner: OwnerId,
    callback_pin: u64,
    trigger: TimerTrigger,
}

#[derive(Clone, Debug)]
pub enum WaitCondition {
    SimTime(f64),
    Tick(u64),
    Event {
        event_name: String,
        deadline: Option<f64>,
    },
    Dialog {
        player_id: u32,
        modal_id: String,
        deadline: Option<f64>,
    },
}

#[derive(Clone, Debug)]
struct SuspendedCoro {
    owner: OwnerId,
    thread: ThreadId,
    condition: WaitCondition,
}

/// Zadanie gotowe do uruchomienia w bieżącym ticku serwera.
#[derive(Clone, Debug)]
pub enum DueWork {
    Timer {
        owner: OwnerId,
        callback_pin: u64,
        /// `true`, jeśli timer jednorazowy i jego pin można zwolnić po wywołaniu.
        one_shot: bool,
    },
    ResumeCoro {
        owner: OwnerId,
        thread: ThreadId,
        /// `true`, jeśli wybudzenie nastąpiło przez timeout `wait_event` (zwraca `nil`).
        timed_out: bool,
    },
}

/// Harmonogram zadań i korutyn skryptowych zarządzany przez `ScriptHost`.
#[derive(Default)]
pub struct ScriptScheduler {
    next_id: u64,
    timers: Vec<ScheduledTimer>,
    coros: Vec<SuspendedCoro>,
}

impl ScriptScheduler {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            timers: Vec::new(),
            coros: Vec::new(),
        }
    }

    fn alloc_handle(&mut self) -> TaskHandle {
        let h = TaskHandle(self.next_id.max(1));
        self.next_id = h.0.wrapping_add(1).max(1);
        h
    }

    pub fn schedule_after(
        &mut self,
        owner: OwnerId,
        sim_time: f64,
        delay_secs: f64,
        callback_pin: u64,
    ) -> TaskHandle {
        let handle = self.alloc_handle();
        self.timers.push(ScheduledTimer {
            handle,
            owner,
            callback_pin,
            trigger: TimerTrigger::SimTime {
                fire_at: sim_time + delay_secs.max(0.0),
                repeat_secs: None,
            },
        });
        handle
    }

    pub fn schedule_every(
        &mut self,
        owner: OwnerId,
        sim_time: f64,
        interval_secs: f64,
        callback_pin: u64,
    ) -> TaskHandle {
        let handle = self.alloc_handle();
        let step = interval_secs.max(0.05);
        self.timers.push(ScheduledTimer {
            handle,
            owner,
            callback_pin,
            trigger: TimerTrigger::SimTime {
                fire_at: sim_time + step,
                repeat_secs: Some(step),
            },
        });
        handle
    }

    pub fn schedule_after_ticks(
        &mut self,
        owner: OwnerId,
        current_tick: u64,
        delay_ticks: u64,
        callback_pin: u64,
    ) -> TaskHandle {
        let handle = self.alloc_handle();
        self.timers.push(ScheduledTimer {
            handle,
            owner,
            callback_pin,
            trigger: TimerTrigger::Tick {
                fire_at_tick: current_tick.saturating_add(delay_ticks.max(1)),
            },
        });
        handle
    }

    /// Anuluje timer i zwraca jego `callback_pin` (jeśli istniał), aby VM mógł zwolnić pin.
    pub fn cancel(&mut self, owner: OwnerId, handle: TaskHandle) -> Option<u64> {
        let pos = self
            .timers
            .iter()
            .position(|t| t.handle == handle && t.owner == owner)?;
        Some(self.timers.remove(pos).callback_pin)
    }

    pub fn park_coro(&mut self, owner: OwnerId, thread: ThreadId, condition: WaitCondition) {
        self.coros.push(SuspendedCoro {
            owner,
            thread,
            condition,
        });
    }

    pub fn has_event_waiters(&self) -> bool {
        self.coros
            .iter()
            .any(|c| matches!(c.condition, WaitCondition::Event { .. }))
    }

    /// Zwraca listę wszystkich korutyn czekających na zdarzenie `event_name` (usuwając je z kolejki).
    pub fn take_event_waiters(&mut self, event_name: &str) -> Vec<(OwnerId, ThreadId)> {
        let mut woken = Vec::new();
        let mut i = 0;
        while i < self.coros.len() {
            let matches_ev = matches!(
                &self.coros[i].condition,
                WaitCondition::Event { event_name: n, .. } if n == event_name
            );
            if matches_ev {
                let c = self.coros.remove(i);
                woken.push((c.owner, c.thread));
            } else {
                i += 1;
            }
        }
        woken
    }

    pub fn has_dialog_waiters(&self) -> bool {
        self.coros
            .iter()
            .any(|c| matches!(c.condition, WaitCondition::Dialog { .. }))
    }

    /// Zwraca i usuwa korutyny oczekujące na wybór w dialogu (`task.wait_dialog`) gracza.
    pub fn take_dialog_waiters(&mut self, player_id: u32, modal_id: &str) -> Vec<(OwnerId, ThreadId)> {
        let mut woken = Vec::new();
        let mut i = 0;
        while i < self.coros.len() {
            let matches_dlg = matches!(
                &self.coros[i].condition,
                WaitCondition::Dialog { player_id: pid, modal_id: mid, .. }
                    if *pid == player_id && (mid.is_empty() || modal_id.is_empty() || mid == modal_id)
            );
            if matches_dlg {
                let c = self.coros.remove(i);
                woken.push((c.owner, c.thread));
            } else {
                i += 1;
            }
        }
        woken
    }

    /// Zwraca i usuwa wszystkie korutyny dialogowe gracza (np. przy rozłączeniu).
    pub fn take_player_dialog_waiters(&mut self, player_id: u32) -> Vec<(OwnerId, ThreadId)> {
        let mut woken = Vec::new();
        let mut i = 0;
        while i < self.coros.len() {
            let matches_dlg = matches!(
                &self.coros[i].condition,
                WaitCondition::Dialog { player_id: pid, .. } if *pid == player_id
            );
            if matches_dlg {
                let c = self.coros.remove(i);
                woken.push((c.owner, c.thread));
            } else {
                i += 1;
            }
        }
        woken
    }

    /// Zbiera wszystkie timery i korutyny gotowe do wykonania w chwili `(sim_time, current_tick)`.
    pub fn collect_due(&mut self, sim_time: f64, current_tick: u64) -> Vec<DueWork> {
        let mut due = Vec::new();

        let mut i = 0;
        while i < self.timers.len() {
            let ready = match self.timers[i].trigger {
                TimerTrigger::SimTime { fire_at, .. } => sim_time >= fire_at,
                TimerTrigger::Tick { fire_at_tick } => current_tick >= fire_at_tick,
            };
            if !ready {
                i += 1;
                continue;
            }
            match self.timers[i].trigger {
                TimerTrigger::SimTime {
                    fire_at,
                    repeat_secs: Some(interval),
                } => {
                    let next_fire = (fire_at + interval).max(sim_time + 0.001);
                    let owner = self.timers[i].owner;
                    let pin = self.timers[i].callback_pin;
                    self.timers[i].trigger = TimerTrigger::SimTime {
                        fire_at: next_fire,
                        repeat_secs: Some(interval),
                    };
                    due.push(DueWork::Timer {
                        owner,
                        callback_pin: pin,
                        one_shot: false,
                    });
                    i += 1;
                }
                TimerTrigger::SimTime {
                    repeat_secs: None, ..
                }
                | TimerTrigger::Tick { .. } => {
                    let t = self.timers.remove(i);
                    due.push(DueWork::Timer {
                        owner: t.owner,
                        callback_pin: t.callback_pin,
                        one_shot: true,
                    });
                }
            }
        }

        let mut j = 0;
        while j < self.coros.len() {
            let wake = match &self.coros[j].condition {
                WaitCondition::SimTime(at) => (sim_time >= *at).then_some(false),
                WaitCondition::Tick(at) => (current_tick >= *at).then_some(false),
                WaitCondition::Event {
                    deadline: Some(at), ..
                }
                | WaitCondition::Dialog {
                    deadline: Some(at), ..
                } => (sim_time >= *at).then_some(true),
                WaitCondition::Event { deadline: None, .. }
                | WaitCondition::Dialog { deadline: None, .. } => None,
            };
            if let Some(timed_out) = wake {
                let c = self.coros.remove(j);
                due.push(DueWork::ResumeCoro {
                    owner: c.owner,
                    thread: c.thread,
                    timed_out,
                });
            } else {
                j += 1;
            }
        }

        due
    }

    /// Usuwa wszystkie timery i korutyny należące do `owner` (np. podczas reloadu/wyłączenia pluginu).
    /// Zwraca liczbę usuniętych timerów i korutyn.
    pub fn remove_by_owner(&mut self, owner: OwnerId) -> (usize, usize) {
        let prev_t = self.timers.len();
        self.timers.retain(|t| t.owner != owner);
        let prev_c = self.coros.len();
        self.coros.retain(|c| c.owner != owner);
        (prev_t - self.timers.len(), prev_c - self.coros.len())
    }

    pub fn counts_for_owner(&self, owner: OwnerId) -> (usize, usize) {
        let t = self.timers.iter().filter(|x| x.owner == owner).count();
        let c = self.coros.iter().filter(|x| x.owner == owner).count();
        (t, c)
    }
}
