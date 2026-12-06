//! Obsługa stanu `GameState::ScriptModal`: wejście myszy/klawiatury/gamepada i renderowanie nakładki GUI skryptów.

use crate::app::{AppOutput, GameState, InputState, RustCraftApp};
use crate::core::controls::Action;

impl RustCraftApp {
    pub(crate) fn update_and_render_script_modal(
        &mut self,
        input: &InputState,
        out: &mut AppOutput,
    ) {
        let left_click = (input.mouse_left && !self.prev_left_down)
            || input.gp_south_just_pressed
            || input.gp_right_trigger_just_pressed;
        let right_click = (!self.prev_right_down && input.mouse_right)
            || input.gp_west_just_pressed;
        let esc_or_close = (input.key_escape && !self.prev_escape_down)
            || self.controls.is_just_pressed(Action::Pause)
            || input.gp_east_just_pressed;
        let enter_or_south = (input.key_enter && !self.prev_enter_down)
            || input.gp_south_just_pressed;
        let up_just = (input.key_up && !self.prev_up_arrow_down)
            || input.gp_dpad_up_just_pressed
            || input.gp_menu_up;
        let down_just = (input.key_down && !self.prev_down_arrow_down)
            || input.gp_dpad_down_just_pressed
            || input.gp_menu_down;
        let digit_just = (1..=9).find(|&d| input.key_digits[d] && !self.prev_key_digits[d]);

        let action = if let Some(ref mut modal) = self.script_modal {
            crate::ui::handle_script_modal_input(
                modal,
                self.width,
                self.height,
                input.mouse_pos,
                left_click,
                right_click,
                esc_or_close,
                enter_or_south,
                up_just,
                down_just,
                digit_just,
            )
        } else {
            self.state = GameState::Playing;
            out.request_capture_mouse = true;
            return;
        };

        if let Some(act) = action {
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            let close_now = act.action_kind == 1;
            self.send_session_script_modal_action(
                act.modal_id,
                act.action_kind,
                act.index,
                act.button,
            );
            if close_now {
                self.script_modal = None;
                self.state = GameState::Playing;
                out.request_capture_mouse = true;
            }
        }

        self.renderer.fog_enabled = self.settings.fog;
        self.render_menu_world_backdrop();
        self.renderer.draw_script_hud(&self.script_hud);
        if let Some(ref modal) = self.script_modal {
            let draw_cursor = !self.is_gamepad_active;
            self.renderer
                .draw_script_modal(modal, &self.item_metas, input.mouse_pos, draw_cursor);
        }
    }
}
