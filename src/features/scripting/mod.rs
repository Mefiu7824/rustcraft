//! Fasada silnika skryptowego Lua 5.4 po stronie serwera (`ScriptHost`, manifesty, magazyn, scheduler).
//! Zero zależności zewnętrznych i zero platformowego `#[cfg]` — w pełni przenośny między desktopem, Vitą, Androidem i WASM.

mod bindings;
mod host;
pub mod lua;
mod luals;
mod manifest;
mod profiler;
mod scheduler;
mod store;
mod test_runner;
#[cfg(test)]
mod tests;

pub use host::{PluginStatus, PluginSummary, ScriptHost};
pub use luals::{generate_luals_definitions, write_luals_definitions};
pub use manifest::{
    discover_plugins_in_dir, load_package_from_dir, load_save_slot_packages, parse_manifest_json,
    validate_relative_script_path, ScriptKind, ScriptLimits, ScriptManifest, ScriptPackage,
};
pub use profiler::{ProfileBucket, ProfileRow, ScriptProfiler};
pub use scheduler::{ScriptScheduler, TaskHandle};
pub use store::{PluginStore, ScriptStore, StoreValue};
pub use test_runner::{
    run_headless_test_script, run_headless_test_source, HeadlessTestState, TestRunReport,
};
