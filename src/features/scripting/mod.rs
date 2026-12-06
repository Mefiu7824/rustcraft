//! Fasada silnika skryptowego Lua 5.4 po stronie serwera (`ScriptHost`, manifesty, magazyn, scheduler).
//! Zero zależności zewnętrznych i zero platformowego `#[cfg]` — w pełni przenośny między desktopem, Vitą, Androidem i WASM.

mod bindings;
mod host;
pub mod lua;
mod manifest;
mod scheduler;
mod store;
#[cfg(test)]
mod tests;

pub use host::{PluginStatus, PluginSummary, ScriptHost};
pub use manifest::{
    discover_plugins_in_dir, load_package_from_dir, parse_manifest_json,
    validate_relative_script_path, ScriptKind, ScriptLimits, ScriptManifest, ScriptPackage,
};
pub use scheduler::{ScriptScheduler, TaskHandle};
pub use store::{PluginStore, ScriptStore, StoreValue};
