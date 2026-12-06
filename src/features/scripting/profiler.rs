//! Lekki profiler wydajności skryptów Lua (`ScriptProfiler`) dla komendy `/script profile`.
//! Mierzy liczbę wywołań, średni i maksymalny czas wykonania (`us`) per `(plugin_id, hook)` bez platformowego `#[cfg]`.

use std::collections::HashMap;

use crate::platform::system::monotonic_seconds;

const MAX_PROFILE_BUCKETS: usize = 512;

/// Surowe statystyki pojedynczej pary `(plugin_id, category)`.
#[derive(Clone, Debug, Default)]
pub struct ProfileBucket {
    pub calls: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub last_us: u64,
}

/// Posortowany wiersz raportu profilera gotowy do wyświetlenia w czacie lub konsoli.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    pub plugin_id: String,
    pub category: String,
    pub calls: u64,
    pub avg_us: u64,
    pub max_us: u64,
    pub total_us: u64,
}

/// Rejestr pomiarów czasu wykonania skryptów Lua z opcjonalnym oknem czasowym (`/script profile <secs>`).
#[derive(Clone, Debug)]
pub struct ScriptProfiler {
    buckets: HashMap<(String, String), ProfileBucket>,
    started_at: f64,
    stop_at: Option<f64>,
    enabled: bool,
}

impl Default for ScriptProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptProfiler {
    pub fn new() -> Self {
        Self {
            buckets: HashMap::new(),
            started_at: monotonic_seconds(),
            stop_at: None,
            enabled: true,
        }
    }

    /// Zwraca aktualny monotoniczny znacznik czasu w sekundach (działa również na WASM i PS Vita).
    #[inline]
    pub fn now_secs() -> f64 {
        monotonic_seconds()
    }

    /// Czy profiler aktualnie zbiera próbki (uwzględniając opcjonalny koniec okna czasowego).
    #[inline]
    pub fn is_recording(&self, now_secs: f64) -> bool {
        if !self.enabled {
            return false;
        }
        self.stop_at.map_or(true, |end| now_secs <= end)
    }

    /// Rejestruje pojedyncze wywołanie `category` dla pluginu `plugin_id`.
    pub fn record_duration(&mut self, plugin_id: &str, category: &str, start_secs: f64) {
        let now = monotonic_seconds();
        if !self.is_recording(now) {
            return;
        }
        let elapsed_s = (now - start_secs).max(0.0);
        let elapsed_us = (elapsed_s * 1_000_000.0).round() as u64;
        self.record_us(plugin_id, category, elapsed_us);
    }

    /// Rejestruje bezpośrednio zmierzony czas w mikrosekundach (używane także w testach deterministycznych).
    pub fn record_us(&mut self, plugin_id: &str, category: &str, elapsed_us: u64) {
        let key = (plugin_id.to_string(), category.to_string());
        if !self.buckets.contains_key(&key) && self.buckets.len() >= MAX_PROFILE_BUCKETS {
            return;
        }
        let entry = self.buckets.entry(key).or_default();
        entry.calls = entry.calls.saturating_add(1);
        entry.total_us = entry.total_us.saturating_add(elapsed_us);
        entry.max_us = entry.max_us.max(elapsed_us);
        entry.last_us = elapsed_us;
    }

    /// Zeruje statystyki i otwiera ciągłe zbieranie od bieżącego momentu.
    pub fn reset(&mut self) {
        self.buckets.clear();
        self.started_at = monotonic_seconds();
        self.stop_at = None;
        self.enabled = true;
    }

    /// Zeruje statystyki i rozpoczyna okno pomiarowe trwające `duration_secs` sekund.
    pub fn start_window(&mut self, duration_secs: f64) {
        let dur = duration_secs.clamp(1.0, 300.0);
        let now = monotonic_seconds();
        self.buckets.clear();
        self.started_at = now;
        self.stop_at = Some(now + dur);
        self.enabled = true;
    }

    /// Usuwa wpisy dla wyładowanego pluginu.
    pub fn remove_plugin(&mut self, plugin_id: &str) {
        self.buckets.retain(|(pid, _), _| pid != plugin_id);
    }

    /// Zwraca czas trwania bieżącego okna pomiarowego w sekundach.
    pub fn elapsed_window_secs(&self) -> f64 {
        let now = monotonic_seconds();
        let end = self.stop_at.map_or(now, |stop| now.min(stop));
        (end - self.started_at).max(0.0)
    }

    /// Zwraca listę wierszy posortowaną malejąco po `total_us`.
    pub fn snapshot_sorted(&self) -> Vec<ProfileRow> {
        let mut rows: Vec<ProfileRow> = self
            .buckets
            .iter()
            .map(|((plugin_id, category), b)| ProfileRow {
                plugin_id: plugin_id.clone(),
                category: category.clone(),
                calls: b.calls,
                avg_us: if b.calls > 0 { b.total_us / b.calls } else { 0 },
                max_us: b.max_us,
                total_us: b.total_us,
            })
            .collect();
        rows.sort_by(|a, b| {
            b.total_us
                .cmp(&a.total_us)
                .then_with(|| b.calls.cmp(&a.calls))
                .then_with(|| a.plugin_id.cmp(&b.plugin_id))
                .then_with(|| a.category.cmp(&b.category))
        });
        rows
    }

    /// Formatuje czytelny raport tabelaryczny na potrzeby `/script profile`.
    pub fn format_report(&self, max_rows: usize) -> Vec<String> {
        let rows = self.snapshot_sorted();
        let window_s = self.elapsed_window_secs();
        let state = match self.stop_at {
            Some(end) if monotonic_seconds() > end => "finished",
            Some(_) => "capturing",
            None => "live",
        };
        if rows.is_empty() {
            return vec![format!(
                "Script profile ({state}, {window_s:.1}s): no recorded calls yet."
            )];
        }
        let total_calls: u64 = rows.iter().map(|r| r.calls).sum();
        let total_ms: f64 = rows.iter().map(|r| r.total_us as f64).sum::<f64>() / 1000.0;
        let mut lines = Vec::with_capacity(rows.len().min(max_rows) + 3);
        lines.push(format!(
            "Script profile ({state}, {window_s:.1}s, {total_calls} calls, {total_ms:.2}ms total):"
        ));
        lines.push("  plugin | hook | calls | avg_us | max_us | total_ms".to_string());
        for row in rows.into_iter().take(max_rows) {
            lines.push(format!(
                "  {} | {} | {} | {}us | {}us | {:.2}ms",
                row.plugin_id,
                row.category,
                row.calls,
                row.avg_us,
                row.max_us,
                row.total_us as f64 / 1000.0,
            ));
        }
        lines
    }
}
