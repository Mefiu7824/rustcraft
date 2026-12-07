//! Interakcja z ekranem handlu z osadnikiem (`VillagerTrade`) w `RustCraftApp`.

use crate::core::controls::Action;
use crate::features::player::VillagerProfession;
use crate::features::ui::{draw_villager_trade_ui, VillagerTradeLayout, VillagerTradeSlotTarget};

use crate::app::{AppOutput, GameState, InputState, RustCraftApp};

impl RustCraftApp {
    pub(crate) fn update_and_render_villager_trade(
        &mut self,
        dt: f32,
        input: &InputState,
        mob_id: u32,
        mut selected_trade: usize,
        out: &mut AppOutput,
    ) {
        let mouse_pos = input.mouse_pos;
        let left_down = input.mouse_left;

        let _ = dt;
        if self.is_close_container_pressed(input) {
            self.state = GameState::Playing;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.7, 1.0);
            out.request_capture_mouse = true;
            return;
        }

        out.cursor_visible = Some(true);
        out.request_release_mouse = true;

        let mut trade_count = 0;
        let mut profession = VillagerProfession::Farmer;
        let mut mob_pos = self.camera.position;

        if let Some(mob) = self.mob_manager.mobs.iter().find(|m| m.id == mob_id) {
            trade_count = mob.trades.len();
            profession = VillagerProfession::from_u8(mob.villager_profession);
            mob_pos = mob.center_pos();
        }

        if trade_count == 0 {
            self.state = GameState::Playing;
            out.request_capture_mouse = true;
            return;
        }

        if selected_trade >= trade_count {
            selected_trade = 0;
        }

        let scroll_step = crate::app::containers::inventory::resolve_hotbar_scroll_step(
            input.scroll_delta,
            self.settings.invert_scroll,
            self.controls.is_just_pressed(Action::HotbarPrev),
            self.controls.is_just_pressed(Action::HotbarNext),
        );
        if scroll_step > 0 || input.gp_dpad_down_just_pressed || input.gp_menu_down {
            selected_trade = (selected_trade + 1) % trade_count;
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.5, 1.2);
        } else if scroll_step < 0 || input.gp_dpad_up_just_pressed || input.gp_menu_up {
            selected_trade = if selected_trade == 0 {
                trade_count - 1
            } else {
                selected_trade - 1
            };
            self.audio
                .play_sound(crate::audio::SoundId::UiClick, 0.5, 1.2);
        }

        let layout = VillagerTradeLayout::new(self.renderer.width, self.renderer.height);
        let mouse_click = left_down && !self.prev_left_down;
        let click_right = (!self.prev_right_down && input.mouse_right) || input.gp_west_just_pressed;
        let gp_confirm = input.gp_south_just_pressed
            || (input.key_enter && !self.prev_enter_down);
        let mut executed_trade = false;

        if mouse_click || click_right {
            if let Some((mx, my)) = mouse_pos {
                if mouse_click {
                    if let Some(target) = layout.find_target_at(mx as i32, my as i32, trade_count) {
                        match target {
                            VillagerTradeSlotTarget::TradeOption(idx) => {
                                selected_trade = idx;
                                self.audio
                                    .play_sound(crate::audio::SoundId::UiClick, 0.6, 1.1);
                            }
                            VillagerTradeSlotTarget::TradeButton => {
                                executed_trade = true;
                            }
                            _ => {}
                        }
                    } else if self.player.inventory.held_item.is_some()
                        && !layout.panel_rect().contains_point(mx as i32, my as i32)
                    {
                        self.drop_held_cursor_item(true, true);
                    }
                } else if click_right
                    && self.player.inventory.held_item.is_some()
                    && !layout.panel_rect().contains_point(mx as i32, my as i32)
                {
                    self.drop_held_cursor_item(false, true);
                }
            }
        } else if gp_confirm {
            let hovered_opt = mouse_pos
                .and_then(|(mx, my)| layout.find_target_at(mx as i32, my as i32, trade_count));
            match hovered_opt {
                Some(VillagerTradeSlotTarget::TradeOption(idx)) if idx != selected_trade => {
                    selected_trade = idx;
                    self.audio
                        .play_sound(crate::audio::SoundId::UiClick, 0.6, 1.1);
                }
                _ => {
                    executed_trade = true;
                }
            }
        }

        if executed_trade {
            let shift_held = input.key_shift || input.gp_left_trigger > 0.35;
            let max_trades = if shift_held { 64usize } else { 1usize };
            let mut executed_count = 0usize;
            if let Some(mob) = self.mob_manager.mobs.iter_mut().find(|m| m.id == mob_id) {
                if let Some(trade) = mob.trades.get_mut(selected_trade) {
                    for _ in 0..max_trades {
                        if trade.is_maxed_out()
                            || !trade.player_can_afford(&self.player)
                            || (shift_held && !self.player.inventory.can_accept(trade.result.block))
                        {
                            break;
                        }
                        if trade.execute(&mut self.player) {
                            executed_count += 1;
                        } else {
                            break;
                        }
                    }
                }
            }
            if executed_count > 0 {
                self.audio
                    .play_sound(crate::audio::SoundId::VillagerTrade, 1.0, 1.0);
                for _ in 0..executed_count {
                    let q_trade = self.quests.record_trade();
                    self.process_quest_completions(q_trade);
                    self.send_session_villager_trade(mob_id, selected_trade as u8);
                }
                self.particles.spawn_growth(mob_pos);
            } else {
                self.audio
                    .play_sound(crate::audio::SoundId::VillagerNo, 1.0, 1.0);
            }
        }

        self.state = GameState::VillagerTrade {
            mob_id,
            selected_trade,
        };
        self.prev_left_down = left_down;

        self.render_menu_world_backdrop();

        let trades_clone = if let Some(mob) = self.mob_manager.mobs.iter().find(|m| m.id == mob_id) {
            mob.trades.clone()
        } else {
            Vec::new()
        };

        draw_villager_trade_ui(
            &mut self.renderer.color_buffer,
            self.renderer.width,
            self.renderer.height,
            profession,
            &trades_clone,
            selected_trade,
            &self.player,
            mouse_pos,
        );
    }
}
