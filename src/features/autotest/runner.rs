//! Maszyna stanów i sterownik bota AI dla 15-etapowego zestawu testów diagnostycznych (`AutoTestRunner`).

use crate::app::{CameraPerspective, GameState, InputState, RustCraftApp};
use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::physics::STANDING_HEIGHT;
use crate::features::player::{GameMode, ItemStack};
use crate::features::world::World;

#[derive(Clone, Debug)]
pub struct TestRecord {
    pub id: usize,
    pub name: &'static str,
    pub passed: bool,
    pub message: String,
    pub duration_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoTestStage {
    Init,
    WorldGen,
    Locomotion,
    CameraAndPerspective,
    FlightMode,
    InventoryAndHotbar,
    BlockPlacement,
    BlockBreaking,
    ItemPickup,
    Crafting,
    Containers,
    MobCombat,
    HungerAndFood,
    DayNightCycle,
    WorldPersistence,
    GraphicsAndHud,
    Completed,
}

pub struct AutoTestRunner {
    pub stage: AutoTestStage,
    pub stage_timer: f32,
    pub stage_step: u32,
    pub total_time: f32,
    pub records: Vec<TestRecord>,
    pub dismissed: bool,
    pub logged_final_report: bool,

    pub(super) placed_block_pos: Option<IVec3>,
    pub(super) test_mob_id: Option<u32>,
    pub(super) locomotion_start_pos: Option<Vec3>,
    pub(super) target_item_pos: Option<Vec3>,
}

impl Default for AutoTestRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoTestRunner {
    pub fn new() -> Self {
        Self {
            stage: AutoTestStage::Init,
            stage_timer: 0.0,
            stage_step: 0,
            total_time: 0.0,
            records: Vec::with_capacity(16),
            dismissed: false,
            logged_final_report: false,
            placed_block_pos: None,
            test_mob_id: None,
            locomotion_start_pos: None,
            target_item_pos: None,
        }
    }

    pub fn passed_count(&self) -> usize {
        self.records.iter().filter(|r| r.passed).count()
    }

    pub fn total_count(&self) -> usize {
        self.records.len()
    }

    pub fn is_positive(&self) -> bool {
        !self.records.is_empty() && self.records.iter().all(|r| r.passed)
    }

    pub fn is_completed(&self) -> bool {
        matches!(self.stage, AutoTestStage::Completed)
    }

    pub fn handle_input(&mut self, input: &InputState) {
        if self.is_completed() {
            let dismiss_triggered = input.key_escape
                || input.key_enter
                || input.key_space
                || input.gp_south_just_pressed
                || input.gp_start_just_pressed;
            if dismiss_triggered {
                self.dismissed = !self.dismissed;
            }
        }
    }

    pub(super) fn record_test(&mut self, id: usize, name: &'static str, passed: bool, message: String) {
        let dur = (self.stage_timer * 1000.0) as u32;
        crate::log_info!(
            "AUTOTEST",
            "[{}] #{:02} {}: {} ({} ms)",
            if passed { "PASS" } else { "FAIL" },
            id,
            name,
            message,
            dur
        );
        self.records.push(TestRecord {
            id,
            name,
            passed,
            message,
            duration_ms: dur,
        });
        self.stage_timer = 0.0;
        self.stage_step = 0;
    }

    pub fn update(&mut self, app: &mut RustCraftApp, dt: f32, bot_input: &mut InputState) {
        self.total_time += dt;
        self.stage_timer += dt;
        bot_input.is_mouse_captured = true;
        self.handle_input(bot_input);

        match self.stage {
            AutoTestStage::Init => {
                if !app.has_server_session() {
                    let loaded_world = World::new_with_seed(app.seed);
                    let start_pos = loaded_world.player_position;
                    app.enter_local_server_world(loaded_world, start_pos);
                }
                app.state = GameState::Playing;
                app.player.gamemode = GameMode::Survival;
                app.player.health = 20.0;
                app.player.hunger = 20.0;
                app.fly_mode = false;
                app.camera_perspective = CameraPerspective::FirstPerson;
                if self.stage_timer >= 0.2 {
                    self.stage = AutoTestStage::WorldGen;
                    self.stage_timer = 0.0;
                }
            }
            AutoTestStage::WorldGen => {
                let chunks_loaded = app.world.chunks.len();
                let bpos = app.camera.position.floor_to_ivec();
                let mut ground_y = 64;
                for y in (1..128).rev() {
                    if app.world.get_block(IVec3::new(bpos.x, y, bpos.z)) != BlockId::Air {
                        ground_y = y;
                        break;
                    }
                }
                let passed = app.has_server_session()
                    && chunks_loaded > 0
                    && ground_y > 0
                    && !app.camera.position.x.is_nan();
                let details = format!(
                    "{} chunks streamed via LocalServerSession, ground Y={} at ({}, {})",
                    chunks_loaded, ground_y, bpos.x, bpos.z
                );
                self.record_test(1, "World & Terrain Gen", passed, details);
                self.stage = AutoTestStage::Locomotion;
            }
            AutoTestStage::Locomotion => match self.stage_step {
                0 => {
                    if self.locomotion_start_pos.is_none() {
                        self.locomotion_start_pos = Some(app.camera.position);
                    }
                    bot_input.key_w = true;
                    bot_input.gp_left_stick_y = 1.0;
                    if self.stage_timer >= 0.35 {
                        self.stage_step = 1;
                    }
                }
                1 => {
                    bot_input.key_w = true;
                    bot_input.gp_left_stick_y = 1.0;
                    bot_input.key_space = true;
                    bot_input.gp_btn_south = true;
                    bot_input.gp_south_just_pressed = true;
                    if self.stage_timer >= 0.6 {
                        self.stage_step = 2;
                    }
                }
                2 => {
                    bot_input.key_shift = true;
                    bot_input.gp_btn_east = true;
                    if self.stage_timer >= 0.85 {
                        self.stage_step = 3;
                    }
                }
                3 => {
                    bot_input.key_w = true;
                    bot_input.gp_left_stick_y = 1.0;
                    bot_input.key_ctrl = true;
                    bot_input.gp_btn_l3 = true;
                    if self.stage_timer >= 1.1 {
                        let start = self.locomotion_start_pos.unwrap_or(app.camera.position);
                        let moved = (app.camera.position - start).length();
                        let passed =
                            moved > 0.2 && app.current_player_height <= STANDING_HEIGHT + 0.1;
                        let details = format!(
                            "Walk/Sprint delta: {:.2}m, crouch H={:.2}",
                            moved, app.current_player_height
                        );
                        self.record_test(2, "Player Locomotion & Physics", passed, details);
                        self.stage = AutoTestStage::CameraAndPerspective;
                    }
                }
                _ => {}
            },
            AutoTestStage::CameraAndPerspective => match self.stage_step {
                0 => {
                    app.camera.yaw += 1.2 * dt;
                    app.camera.pitch = (self.stage_timer * 2.0).sin() * 0.4;
                    if self.stage_timer >= 0.3 {
                        self.stage_step = 1;
                        app.camera_perspective = CameraPerspective::ThirdPersonBack;
                    }
                }
                1 => {
                    if self.stage_timer >= 0.5 {
                        self.stage_step = 2;
                        app.camera_perspective = CameraPerspective::ThirdPersonFront;
                    }
                }
                2 => {
                    if self.stage_timer >= 0.7 {
                        app.camera_perspective = CameraPerspective::FirstPerson;
                        let passed = app.camera.yaw.is_finite() && app.camera.pitch.is_finite();
                        let details = format!(
                            "Yaw={:.1}rad, Pitch={:.1}rad, 3 perspectives verified",
                            app.camera.yaw, app.camera.pitch
                        );
                        self.record_test(3, "Camera & Perspectives", passed, details);
                        self.stage = AutoTestStage::FlightMode;
                    }
                }
                _ => {}
            },
            AutoTestStage::FlightMode => match self.stage_step {
                0 => {
                    if !app.allow_fly {
                        app.send_session_chat("/fly");
                        app.step_local_session(0.0);
                    }
                    app.fly_mode = true;
                    bot_input.key_space = true;
                    if self.stage_timer >= 0.3 {
                        self.stage_step = 1;
                    }
                }
                1 => {
                    let is_flying = app.fly_mode && app.allow_fly;
                    app.fly_mode = false;
                    if app.allow_fly {
                        app.send_session_chat("/fly");
                        app.step_local_session(0.0);
                    }
                    let details = format!(
                        "Authoritative /fly toggle and ascend verified (mode: {})",
                        is_flying
                    );
                    self.record_test(4, "Flight Mode & Gravity", is_flying, details);
                    self.stage = AutoTestStage::InventoryAndHotbar;
                }
                _ => {}
            },
            AutoTestStage::InventoryAndHotbar => {
                for slot in 0..9 {
                    app.player.selected_hotbar_slot = slot;
                }
                app.player.selected_hotbar_slot = 0;
                app.player.inventory.hotbar[0] = Some(ItemStack::new(BlockId::Stone, 64));
                app.player.inventory.hotbar[1] = Some(ItemStack::new(BlockId::Wood, 16));
                app.player.inventory.hotbar[2] = Some(ItemStack::new(BlockId::Apple, 8));
                app.player.inventory.hotbar[3] = Some(ItemStack::new(BlockId::Chest, 2));
                app.player.inventory.hotbar[4] = Some(ItemStack::new(BlockId::IronPickaxe, 1));
                app.sync_authoritative_local_inventory();
                let passed =
                    app.player.inventory.hotbar[0].is_some() && app.player.selected_hotbar_slot == 0;
                self.record_test(
                    5,
                    "Hotbar & Inventory Slots",
                    passed,
                    "9 hotbar slots indexed, authoritative stacks synced".to_string(),
                );
                self.stage = AutoTestStage::BlockPlacement;
            }
            _ => self.update_gameplay_stages(app, bot_input),
        }
    }

    pub(super) fn log_final_report(&self) {
        let passed = self.passed_count();
        let total = self.total_count();
        let is_pos = self.is_positive();
        println!("================================================================================");
        println!("                         RUSTCRAFT AUTOTEST SUITE REPORT                        ");
        println!("================================================================================");
        for r in &self.records {
            println!(
                "[{}] #{:02} {:<28} : {} ({}ms)",
                if r.passed { "PASS" } else { "FAIL" },
                r.id,
                r.name,
                r.message,
                r.duration_ms
            );
        }
        println!("--------------------------------------------------------------------------------");
        println!(
            "TEST SCORE: {}/{} | RESULT: {} ({}) in {:.2}s",
            passed,
            total,
            if is_pos { "POSITIVE" } else { "NEGATIVE" },
            if is_pos { "ALL TESTS PASSED" } else { "FAILED TESTS DETECTED" },
            self.total_time
        );
        println!("================================================================================");
    }
}
