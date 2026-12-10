//! Per-frame action evaluation state (`ControlsManager`) with edge detection.
//! Reads `InputState` snapshots and updates active/just-pressed flags without allocations.

use crate::app::InputState;

use super::{Action, ControlsConfig, ACTION_COUNT};

pub struct ControlsManager {
    pub config: ControlsConfig,
    active_now: [bool; ACTION_COUNT],
    active_prev: [bool; ACTION_COUNT],
    just_pressed: [bool; ACTION_COUNT],
    prev_mouse_captured: bool,
}

impl Default for ControlsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlsManager {
    pub fn new() -> Self {
        Self {
            config: ControlsConfig::load(),
            active_now: [false; ACTION_COUNT],
            active_prev: [false; ACTION_COUNT],
            just_pressed: [false; ACTION_COUNT],
            prev_mouse_captured: false,
        }
    }

    pub fn reload(&mut self) {
        self.config = ControlsConfig::load();
    }

    /// Evaluates all inputs for the current frame.
    pub fn update(&mut self, input: &InputState) {
        self.active_prev = self.active_now;
        // DLACZEGO: Gdy kursor przechodzi z trybu UI do przechwyconego (`false -> true`),
        // przyciski trzymane przed zamknięciem kontenera/menu nie mogą wywołać fałszywego `just_pressed`.
        let just_captured = !self.prev_mouse_captured && input.is_mouse_captured;

        for action in Action::ALL {
            let idx = action.index();
            let binding = &self.config.bindings[idx];
            let mut active = binding.gamepad.iter().any(|gp| gp.is_down(input));
            let mut gated_activation = false;

            if !active {
                let mouse_unconditional = matches!(
                    action,
                    Action::HotbarPrev | Action::HotbarNext | Action::Pause | Action::Inventory
                );
                let mouse_allowed = mouse_unconditional || input.is_mouse_captured;
                if mouse_allowed && binding.mouse.iter().any(|m| m.is_down(input)) {
                    active = true;
                    gated_activation = !mouse_unconditional;
                }
            }

            if !active {
                let key_unconditional = matches!(
                    action,
                    Action::Pause
                        | Action::Inventory
                        | Action::Save
                        | Action::ToggleFly
                        | Action::ToggleGamemode
                        | Action::Questbook
                        | Action::WorldMap
                        | Action::CameraPerspective
                        | Action::ToggleHud
                        | Action::Screenshot
                        | Action::ToggleDebug
                        | Action::ToggleFullscreen
                );
                let key_allowed = key_unconditional || input.is_mouse_captured;
                if key_allowed && binding.keys.iter().any(|k| k.is_down(input)) {
                    active = true;
                    gated_activation = !key_unconditional;
                }
            }

            self.active_now[idx] = active;
            let suppress_edge = just_captured && gated_activation;
            let edge = !suppress_edge && active && !self.active_prev[idx];
            let gp_edge = binding.gamepad.iter().any(|gp| gp.is_just_pressed(input));
            self.just_pressed[idx] = edge || gp_edge;
        }

        self.prev_mouse_captured = input.is_mouse_captured;
    }

    #[inline(always)]
    pub fn is_active(&self, action: Action) -> bool {
        self.active_now[action.index()]
    }

    #[inline(always)]
    pub fn is_just_pressed(&self, action: Action) -> bool {
        self.just_pressed[action.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GamepadInput, KeyCode, MouseInput};
    use super::*;

    #[test]
    fn test_controls_parsing() {
        let json = include_str!("../../../controls.json");
        let cfg = ControlsConfig::from_json(json).expect("Should parse controls.json");

        let hotbar_prev = &cfg.bindings[Action::HotbarPrev.index()];
        assert!(hotbar_prev.gamepad.contains(&GamepadInput::LB));
        assert!(hotbar_prev.mouse.contains(&MouseInput::WheelUp));

        let hotbar_next = &cfg.bindings[Action::HotbarNext.index()];
        assert!(hotbar_next.gamepad.contains(&GamepadInput::RB));
        assert!(hotbar_next.mouse.contains(&MouseInput::WheelDown));

        let jump = &cfg.bindings[Action::Jump.index()];
        assert!(jump.keys.contains(&KeyCode::Space));
        assert!(jump.gamepad.contains(&GamepadInput::South));
    }

    #[test]
    fn test_controls_manager_lb_rb_and_left_stick_isolation() {
        let mut manager = ControlsManager::new();
        let mut input = InputState {
            gp_left_stick_x: -0.95,
            is_mouse_captured: true,
            ..Default::default()
        };

        manager.update(&input);
        assert!(!manager.is_active(Action::HotbarPrev));
        assert!(!manager.is_just_pressed(Action::HotbarPrev));
        assert!(!manager.is_active(Action::HotbarNext));
        assert!(!manager.is_just_pressed(Action::HotbarNext));

        input.gp_btn_lb = true;
        input.gp_lb_just_pressed = true;
        manager.update(&input);
        assert!(manager.is_active(Action::HotbarPrev));
        assert!(manager.is_just_pressed(Action::HotbarPrev));
        assert!(!manager.is_active(Action::HotbarNext));

        input.gp_btn_lb = false;
        input.gp_lb_just_pressed = false;
        input.gp_btn_rb = true;
        input.gp_rb_just_pressed = true;
        manager.update(&input);
        assert!(!manager.is_active(Action::HotbarPrev));
        assert!(manager.is_active(Action::HotbarNext));
        assert!(manager.is_just_pressed(Action::HotbarNext));
    }

    #[test]
    fn test_custom_controls_json() {
        let custom_json = r#"{
            "jump": { "keys": ["W"], "gamepad": ["North"] },
            "inventory": { "keys": ["I"], "gamepad": ["Select"] }
        }"#;

        let cfg = ControlsConfig::from_json(custom_json).expect("Custom controls should parse");
        let jump = &cfg.bindings[Action::Jump.index()];
        assert_eq!(jump.keys, vec![KeyCode::W]);
        assert_eq!(jump.gamepad, vec![GamepadInput::North]);

        let inv = &cfg.bindings[Action::Inventory.index()];
        assert_eq!(inv.gamepad, vec![GamepadInput::Select]);
    }

    #[test]
    fn test_rebind_and_to_json_roundtrip() {
        let mut cfg = ControlsConfig::default_bindings();
        cfg.rebind_key(Action::Jump, KeyCode::F13);
        cfg.rebind_mouse(Action::AttackBreak, MouseInput::Mouse4);
        cfg.rebind_gamepad(Action::Sprint, GamepadInput::RightTrigger);

        let json = cfg.to_json();
        let parsed = ControlsConfig::from_json(&json).expect("Serialized controls should parse");

        assert_eq!(parsed.bindings[Action::Jump.index()].keys, vec![KeyCode::F13]);
        assert_eq!(parsed.bindings[Action::AttackBreak.index()].mouse, vec![MouseInput::Mouse4]);
        assert_eq!(parsed.bindings[Action::Sprint.index()].gamepad, vec![GamepadInput::RightTrigger]);
    }

    #[test]
    fn test_f_keys_above_12_and_extra_mouse() {
        assert_eq!(KeyCode::from_str("f13"), Some(KeyCode::F13));
        assert_eq!(KeyCode::from_str("F24"), Some(KeyCode::F24));
        assert_eq!(KeyCode::F13.display_name(), "F13");
        assert_eq!(KeyCode::F24.display_name(), "F24");

        assert_eq!(MouseInput::from_str("mouse4"), Some(MouseInput::Mouse4));
        assert_eq!(MouseInput::from_str("mouse5"), Some(MouseInput::Mouse5));
        assert_eq!(MouseInput::Mouse4.display_name(), "Mysz 4 (Wstecz)");
        assert_eq!(MouseInput::Mouse5.display_name(), "Mysz 5 (Dalej)");

        let mut input = InputState::default();
        input.keys_down.insert(KeyCode::F15);
        input.mouse_4 = true;

        assert!(KeyCode::F15.is_down(&input));
        assert!(!KeyCode::F16.is_down(&input));
        assert!(MouseInput::Mouse4.is_down(&input));
        assert!(!MouseInput::Mouse5.is_down(&input));
    }

    #[test]
    fn test_mouse_capture_transition_does_not_trigger_just_pressed() {
        let mut manager = ControlsManager::new();
        let mut input = InputState {
            mouse_right: true,
            is_mouse_captured: false,
            ..Default::default()
        };

        // Held while uncaptured (e.g. inside chest UI): must not activate or trigger just_pressed.
        manager.update(&input);
        assert!(!manager.is_active(Action::UsePlace));
        assert!(!manager.is_just_pressed(Action::UsePlace));

        // Capture transitions false -> true while mouse_right is still held: must not trigger just_pressed.
        input.is_mouse_captured = true;
        manager.update(&input);
        assert!(manager.is_active(Action::UsePlace));
        assert!(!manager.is_just_pressed(Action::UsePlace));

        // Release, then press again while captured: must trigger just_pressed normally.
        input.mouse_right = false;
        manager.update(&input);
        assert!(!manager.is_active(Action::UsePlace));

        input.mouse_right = true;
        manager.update(&input);
        assert!(manager.is_active(Action::UsePlace));
        assert!(manager.is_just_pressed(Action::UsePlace));
    }

    #[test]
    fn test_function_keys_default_bindings_and_embedded_json() {
        let defaults = ControlsConfig::default_bindings();
        let embedded =
            ControlsConfig::from_json(include_str!("../../../controls.json"))
                .expect("embedded controls.json should parse");

        for cfg in [&defaults, &embedded] {
            assert_eq!(
                cfg.bindings[Action::CameraPerspective.index()].keys,
                vec![KeyCode::F5]
            );
            assert_eq!(cfg.bindings[Action::Save.index()].keys, vec![KeyCode::F6]);
            assert_eq!(
                cfg.bindings[Action::ToggleHud.index()].keys,
                vec![KeyCode::F1]
            );
            assert_eq!(
                cfg.bindings[Action::Screenshot.index()].keys,
                vec![KeyCode::F2]
            );
            assert_eq!(
                cfg.bindings[Action::ToggleDebug.index()].keys,
                vec![KeyCode::F3]
            );
            assert_eq!(
                cfg.bindings[Action::ToggleFullscreen.index()].keys,
                vec![KeyCode::F11]
            );
            assert_eq!(cfg.bindings[Action::Sneak.index()].keys, vec![KeyCode::Shift]);
            assert_eq!(cfg.bindings[Action::Zoom.index()].keys, vec![KeyCode::C]);
            assert!(cfg.bindings[Action::Zoom.index()].gamepad.is_empty());
        }

        for action in [
            Action::CameraPerspective,
            Action::ToggleHud,
            Action::Screenshot,
            Action::ToggleDebug,
            Action::ToggleFullscreen,
            Action::Zoom,
        ] {
            assert!(Action::ALL.contains(&action));
        }
    }

    #[test]
    fn test_migrate_legacy_f5_conflict_moves_save_to_f6_and_preserves_custom_rebinds() {
        let legacy_json = r#"{
            "save": { "keys": ["F5"], "gamepad": [] },
            "camera_perspective": { "keys": ["F5"], "gamepad": ["DpadUp"] }
        }"#;
        let mut legacy = ControlsConfig::from_json(legacy_json).expect("legacy json should parse");
        assert!(legacy.migrate_legacy_f5_conflict());
        assert_eq!(legacy.bindings[Action::Save.index()].keys, vec![KeyCode::F6]);
        assert_eq!(
            legacy.bindings[Action::CameraPerspective.index()].keys,
            vec![KeyCode::F5]
        );
        assert!(!legacy.migrate_legacy_f5_conflict());

        // Intentional non-colliding custom rebind must remain untouched.
        let custom_json = r#"{
            "save": { "keys": ["F5"], "gamepad": [] },
            "camera_perspective": { "keys": ["V"], "gamepad": [] }
        }"#;
        let mut custom = ControlsConfig::from_json(custom_json).expect("custom json should parse");
        assert!(!custom.migrate_legacy_f5_conflict());
        assert_eq!(custom.bindings[Action::Save.index()].keys, vec![KeyCode::F5]);
    }
}

