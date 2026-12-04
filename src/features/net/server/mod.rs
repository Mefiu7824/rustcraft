//! Dedykowany oraz wbudowany serwer multiplayer (`run_dedicated_server`, `EmbeddedServer`, `ServerConfig`).
//! Całkowicie wolny od atrybutów `#[cfg]`.

mod client_io;
mod commands_chat;
mod config;
mod dispatch;
mod properties;
mod runner;
#[cfg(test)]
mod tests_a;
#[cfg(test)]
mod tests_b;
#[cfg(test)]
mod tests_c;
#[cfg(test)]
mod tests_d;

pub use config::{bind_server_listener, parse_seed_value, ServerConfig};
pub use properties::{
    normalize_platform_id, parse_welcome_lines, redact_properties_text, render_default_properties,
    sanitize_motd, PlatformFilterMode,
};
pub use runner::{run_dedicated_server, EmbeddedServer, EmbeddedServerState};
