//! Desktop platform backend (`minifb` windowing, `gilrs` gamepads, native mouse capture, Discord Rich Presence).

pub mod discord;
pub mod gamepad;
mod input_map;
pub mod mouse_capture;
mod window;

pub use discord::DiscordPresenceController;
pub use gamepad::{GamepadEvents, GamepadManager, GamepadState};
pub use mouse_capture::{maximize_window, toggle_fullscreen_window, MouseCapture};
pub use window::run_desktop_app;

