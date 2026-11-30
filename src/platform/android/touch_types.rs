//! Data types for Android multi-touch roles, UI context classification, and container interaction modes.
//! Shared across `touch`, `touch_layout`, `touch_gestures`, `overlay`, and `input_bridge`.

#![allow(dead_code)]

use std::time::Instant;

pub const AMOTION_EVENT_ACTION_DOWN: i32 = 0;
pub const AMOTION_EVENT_ACTION_UP: i32 = 1;
pub const AMOTION_EVENT_ACTION_MOVE: i32 = 2;
pub const AMOTION_EVENT_ACTION_CANCEL: i32 = 3;
pub const AMOTION_EVENT_ACTION_POINTER_DOWN: i32 = 5;
pub const AMOTION_EVENT_ACTION_POINTER_UP: i32 = 6;

pub const HOLD_MINE_DELAY_SECS: f32 = 0.22;
pub const CAMERA_DRAG_DEADZONE: f32 = 4.5;
pub const BUTTON_LOOK_DEADZONE: f32 = 7.0;
pub const WORLDMAP_LONG_PRESS_SECS: f32 = 0.38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchUiKind {
    Playing,
    Chat,
    Container,
    WorldMap,
    ScrollableMenu,
    Menu { show_back: bool },
}

impl TouchUiKind {
    #[inline]
    pub fn is_playing(self) -> bool {
        matches!(self, TouchUiKind::Playing)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuTouchMode {
    #[default]
    Normal,
    Split,
    QuickMove,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LookAnchor {
    pub start_x: f32,
    pub start_y: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub engaged: bool,
}

impl LookAnchor {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            start_x: x,
            start_y: y,
            last_x: x,
            last_y: y,
            engaged: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TouchRole {
    MovementJoystick { origin_x: f32, origin_y: f32 },
    CameraLook {
        start_x: f32,
        start_y: f32,
        last_x: f32,
        last_y: f32,
        start_time: Instant,
        is_dragging: bool,
        is_mining_hold: bool,
    },
    JumpButton(LookAnchor),
    SneakButton,
    SprintButton,
    MineButton(LookAnchor),
    PlaceButton(LookAnchor),
    MenuButton,
    InventoryButton,
    ChatButton,
    QuestButton,
    MapButton,
    MinimapModeButton,
    FlyButton,
    CamButton,
    DropButton,
    HotbarSlot(u8),
    OffhandSlot,
    CloseMenuButton,
    ContainerModeToggle(MenuTouchMode),
    ChatSendButton,
    ChatSlashButton,
    ChatTabButton,
    ChatPrevButton,
    ChatNextButton,
    MapZoomInButton,
    MapZoomOutButton,
    UiPointer {
        start_x: f32,
        start_y: f32,
        last_x: f32,
        last_y: f32,
        start_time: Instant,
        dragged: bool,
        long_press_fired: bool,
        scroll_enabled: bool,
        scroll_accum_y: f32,
    },
}
