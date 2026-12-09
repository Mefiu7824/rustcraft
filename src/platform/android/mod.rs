//! Android Native PAL facade (ANativeWindow surface, multi-touch virtual controls, JNI bridge).
//! Exposes `android_log`, `TouchTracker`, `AndroidGameContext`, and exported JNI activity entrypoints.

#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

mod event_queue;
mod ffi;
mod gamepad;
mod input_bridge;
mod jni;
mod lifecycle;
mod overlay;
mod overlay_primitives;
mod pointer_keyboard;
mod touch;
mod touch_gestures;
mod touch_layout;
mod touch_types;

pub use ffi::*;
pub use jni::*;
pub use lifecycle::*;
pub use pointer_keyboard::AndroidMouseKeyboardState;
pub use touch::TouchTracker;
pub use touch_types::{MenuTouchMode, TouchUiKind};
