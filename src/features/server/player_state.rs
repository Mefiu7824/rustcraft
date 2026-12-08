//! Autorytatywny stan śmierci i respawnu graczy w `ServerCore`.
//! Waliduje śmierć, blokuje duplikaty, rozwiązuje punkt respawnu (łóżko vs spawn świata) i emituje `PlayerState`/`Teleport`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::{PlayerPosUpdate, ServerPacket};
use crate::features::physics::STANDING_EYE_OFFSET;
use crate::features::player::ItemStack;
use crate::features::world::DimensionId;

use super::core::{ServerCore, ServerOutgoing};

#[inline]
fn quantized_health_pair(health: f32, max_health: f32) -> (u16, u16) {
    (
        (health.max(0.0) * 10.0).round() as u16,
        (max_health.max(1.0) * 10.0).round() as u16,
    )
}

#[inline]
fn equipment_packet(player_id: u32, eq: [u8; 6]) -> ServerPacket {
    ServerPacket::PlayerEquipmentSync {
        player_id,
        main_hand: eq[0],
        offhand: eq[1],
        armor: [eq[2], eq[3], eq[4], eq[5]],
    }
}

impl ServerCore {
    pub fn set_player_held_item(&mut self, id: u32, block: Option<u8>) {
        if let Some(p) = self.players.get_mut(&id) {
            let slot = (p.selected_hotbar_slot as usize).min(9);
            p.inventory.hotbar[slot] = block
                .map(BlockId::from_u8)
                .filter(|&b| b != BlockId::Air)
                .map(|b| ItemStack::new(b, 1));
        }
    }

    pub fn set_player_local(&mut self, id: u32, is_local: bool) {
        if let Some(p) = self.players.get_mut(&id) {
            p.is_local = is_local;
        }
    }

    pub(super) fn sync_equipment_on_join(&mut self, joiner_id: u32) {
        let existing: Vec<(u32, [u8; 6])> = self
            .players
            .iter()
            .filter(|(&pid, _)| pid != joiner_id)
            .map(|(&pid, p)| (pid, p.visible_equipment()))
            .collect();
        for (pid, eq) in existing {
            if eq != [0; 6] {
                self.emit(ServerOutgoing::ToPlayer(
                    joiner_id,
                    equipment_packet(pid, eq),
                ));
            }
        }
        if let Some(joiner) = self.players.get_mut(&joiner_id) {
            let eq = joiner.visible_equipment();
            joiner.last_replicated_equipment = eq;
            if eq != [0; 6] {
                self.emit(ServerOutgoing::Broadcast(equipment_packet(joiner_id, eq)));
            }
        }
    }

    pub(crate) fn broadcast_changed_equipment(&mut self) {
        let has_remote_observer = self.players.values().any(|p| !p.is_local);
        let mut updates = Vec::new();
        for p in self.players.values_mut() {
            let eq = p.visible_equipment();
            if eq != p.last_replicated_equipment {
                p.last_replicated_equipment = eq;
                if has_remote_observer {
                    updates.push((p.id, eq));
                }
            }
        }
        for (pid, eq) in updates {
            self.emit(ServerOutgoing::Broadcast(equipment_packet(pid, eq)));
        }
    }

    pub(super) fn sync_health_on_join(&mut self, joiner_id: u32) {
        if !self.config.show_player_health {
            return;
        }
        let existing: Vec<(u32, f32, f32)> = self
            .players
            .iter()
            .filter(|(&pid, _)| pid != joiner_id)
            .map(|(&pid, p)| (pid, p.health, p.max_health))
            .collect();
        for (pid, health, max_health) in existing {
            self.emit(ServerOutgoing::ToPlayer(
                joiner_id,
                ServerPacket::PlayerHealthSync {
                    player_id: pid,
                    health,
                    max_health,
                },
            ));
        }
        let joiner_health = self.players.get_mut(&joiner_id).map(|joiner| {
            joiner.last_replicated_health = quantized_health_pair(joiner.health, joiner.max_health);
            (joiner.health, joiner.max_health)
        });
        if let Some((health, max_health)) = joiner_health {
            self.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync {
                player_id: joiner_id,
                health,
                max_health,
            }));
        }
    }

    pub(crate) fn broadcast_changed_health(&mut self) {
        if !self.config.show_player_health {
            return;
        }
        let has_remote_observer = self.players.values().any(|p| !p.is_local);
        let mut updates = Vec::new();
        for p in self.players.values_mut() {
            let q = quantized_health_pair(p.health, p.max_health);
            if q != p.last_replicated_health {
                p.last_replicated_health = q;
                if has_remote_observer {
                    updates.push((p.id, p.health, p.max_health));
                }
            }
        }
        for (player_id, health, max_health) in updates {
            self.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerHealthSync {
                player_id,
                health,
                max_health,
            }));
        }
    }

    pub(super) fn set_player_eating(&mut self, player_id: u32, food_block: u8) {
        let Some(p) = self.players.get_mut(&player_id) else {
            return;
        };
        let validated = if food_block != 0
            && !p.is_dead
            && p.gamemode != 3
            && BlockId::from_u8(food_block).is_food()
            && p.held_block().map(|b| b.to_u8()) == Some(food_block)
        {
            food_block
        } else {
            0
        };
        if p.eating_food != validated {
            p.eating_food = validated;
            self.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerEatingSync {
                player_id,
                food_block: validated,
            }));
        }
    }

    pub(super) fn sync_eating_on_join(&mut self, joiner_id: u32) {
        let active: Vec<(u32, u8)> = self
            .players
            .iter()
            .filter(|(&pid, p)| pid != joiner_id && p.eating_food != 0)
            .map(|(&pid, p)| (pid, p.eating_food))
            .collect();
        for (player_id, food_block) in active {
            self.emit(ServerOutgoing::ToPlayer(
                joiner_id,
                ServerPacket::PlayerEatingSync {
                    player_id,
                    food_block,
                },
            ));
        }
    }

    pub const PORTAL_PLAYER_SYNC_RADIUS: f32 = 48.0;

    /// Returns `true` if `origin..=target` intersects any open portal opening in `dimension`.
    pub fn is_segment_blocked_by_portal(
        &self,
        dimension: DimensionId,
        origin: Vec3,
        target: Vec3,
    ) -> bool {
        self.portals.iter().any(|link| {
            crate::features::world::ray_hits_quad_segment(
                origin,
                target,
                link.frame_for(dimension).quad_corners(),
            )
            .is_some()
        })
    }

    /// Returns `true` if `player_id` is within `radius` blocks of an open portal in their dimension.
    pub fn is_player_near_portal(&self, player_id: u32, radius: f32) -> bool {
        let Some(player) = self.players.get(&player_id) else {
            return false;
        };
        let dim = DimensionId::from_u8(player.dimension);
        let p_pos = Vec3::new(player.x, player.y, player.z);
        let max_sq = radius * radius;
        self.portals.iter().any(|link| {
            let center = link.frame_for(dim).center();
            (center - p_pos).length_sq() <= max_sq
        })
    }

    /// Filters replicated player positions so cross-dimension updates only reach clients near a portal.
    pub fn filter_player_pos_updates_for_viewer(
        &self,
        viewer_id: u32,
        updates: &[PlayerPosUpdate],
    ) -> Vec<PlayerPosUpdate> {
        let Some(viewer) = self.players.get(&viewer_id) else {
            return Vec::new();
        };
        let viewer_dim = viewer.dimension;
        let near_portal = self.is_player_near_portal(viewer_id, Self::PORTAL_PLAYER_SYNC_RADIUS);
        updates
            .iter()
            .filter(|u| u.dimension == viewer_dim || near_portal)
            .cloned()
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_player_pos(
        &mut self,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        is_sneaking: bool,
        is_sprinting: bool,
        is_blocking: bool,
        dimension: u8,
    ) {
        if let Some(p) = self.players.get_mut(&id) {
            p.x = x;
            p.y = y;
            p.z = z;
            p.yaw = yaw;
            p.pitch = pitch;
            p.is_sneaking = is_sneaking;
            p.is_sprinting = is_sprinting;
            p.is_blocking = is_blocking;
            p.dimension = dimension;
            if p.world_id <= 1 {
                p.world_id = u16::from(dimension);
            }
        }
    }

    pub fn set_player_view_distance(&mut self, id: u32, chunks: u8) {
        if let Some(p) = self.players.get_mut(&id) {
            p.view_distance = chunks.clamp(2, self.config.view_distance.max(2));
        }
    }

    pub fn set_player_ping(&mut self, id: u32, ping_ms: u32) {
        if let Some(p) = self.players.get_mut(&id) {
            p.ping_ms = ping_ms;
        }
    }

    pub fn is_player_dead(&self, id: u32) -> bool {
        self.players.get(&id).is_some_and(|p| p.is_dead)
    }

    pub fn player_dimension(&self, id: u32) -> Option<u8> {
        self.players.get(&id).map(|p| p.dimension)
    }

    pub fn set_player_spawn_point(&mut self, id: u32, spawn_point: Option<(i32, i32, i32)>) {
        if let Some(p) = self.players.get_mut(&id) {
            p.spawn_point = spawn_point;
        }
    }
}

pub(super) fn handle_player_death(
    core: &mut ServerCore,
    player_id: u32,
    cause: crate::features::player::DeathCause,
) -> bool {
    super::inventory_use::clear_player_mining_progress(core, player_id);
    let (dim, nickname, killer, position, gamemode, was_eating) = {
        let Some(p) = core.players.get_mut(&player_id) else {
            return false;
        };
        if p.is_dead {
            return false;
        }
        p.is_dead = true;
        p.last_back_location = Some((p.x, p.y, p.z, p.dimension));
        p.is_sleeping = false;
        p.sleep_bed_pos = None;
        let was_eating = p.eating_food != 0;
        p.eating_food = 0;
        p.health = 0.0;
        p.death_cause = cause;
        let killer = if p.last_attacker_timer > 0.0 {
            p.last_attacker_name.take()
        } else {
            p.last_attacker_name = None;
            None
        };
        p.last_attacker_timer = 0.0;
        if super::simulation::is_night_time(core.time_of_day) || p.witnessed_night {
            p.died_during_night = true;
            p.witnessed_night = false;
        }
        p.jump_boost_amplifier = None;
        p.jump_boost_timer = 0.0;
        (
            p.dimension,
            p.nickname.clone(),
            killer,
            Vec3::new(p.x, p.y, p.z),
            p.gamemode,
            was_eating,
        )
    };
    if was_eating {
        core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerEatingSync {
            player_id,
            food_block: 0,
        }));
    }

    let world_keep_inventory = core
        .players
        .get(&player_id)
        .and_then(|p| core.worlds.rules(p.world_id).keep_inventory)
        .unwrap_or(false);
    let default_death_message = core
        .config
        .enable_death_messages
        .then(|| cause.death_message_with_killer(&nickname, killer.as_deref()));
    let mut death_event = super::api::ServerEvent::PlayerDeath(super::api::PlayerDeathEvent {
        player_id,
        cause,
        killer,
        keep_inventory: world_keep_inventory,
        death_message: default_death_message,
    });
    core.dispatch_event(&mut death_event);
    let (keep_inventory, death_message) = match death_event {
        super::api::ServerEvent::PlayerDeath(ev) => (ev.keep_inventory, ev.death_message),
        _ => (false, None),
    };

    if matches!(gamemode, 0 | 2) && !keep_inventory {
        let drops = if let Some(p) = core.players.get_mut(&player_id) {
            let mut drops = Vec::new();
            drops.extend(p.inventory.hotbar.iter().flatten().copied());
            drops.extend(p.inventory.main.iter().flatten().copied());
            drops.extend(p.inventory.armor.iter().flatten().copied());
            drops.extend(p.inventory.offhand);
            drops.extend(p.cursor_item);
            p.inventory.hotbar = [None; 10];
            p.inventory.main = [None; 27];
            p.inventory.armor = [None; 4];
            p.inventory.offhand = None;
            p.cursor_item = None;
            drops
        } else {
            Vec::new()
        };
        for (index, stack) in drops.into_iter().enumerate() {
            let angle = index as f32 * 2.399_963_1;
            let velocity = Vec3::new(angle.cos(), 2.5, angle.sin());
            core.entities.spawn_item(
                DimensionId::from_u8(dim),
                position,
                velocity,
                stack.block,
                stack.count,
            );
        }
        super::inventory_auth::emit_inventory_sync(core, player_id);
    }
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerState {
        player_id,
        is_dead: true,
        dimension: dim,
    }));
    if let Some(text) = death_message.filter(|msg| !msg.is_empty()) {
        core.emit(ServerOutgoing::Broadcast(ServerPacket::ChatMessage {
            sender: "Server".to_string(),
            text,
            is_system: true,
        }));
    }
    core.send_vitals(player_id);
    if core.config.allow_back_command {
        core.send_system(
            Some(player_id),
            "Use /back to return to your death location.",
        );
    }
    if dim == DimensionId::Overworld.to_u8() {
        super::sim_interact::evaluate_sleep_threshold(core, None);
    }
    true
}

pub(super) fn apply_player_damage(
    core: &mut ServerCore,
    victim_id: u32,
    attacker_id: u32,
    amount: f32,
    knockback_x: f32,
    knockback_z: f32,
    cause: crate::features::player::DeathCause,
    attacker_pos: Option<Vec3>,
) -> bool {
    if !amount.is_finite() || amount <= 0.0 {
        return false;
    }
    let (victim_dim, victim_world_id, victim_pos) = {
        let Some(victim) = core.players.get(&victim_id) else {
            return false;
        };
        if victim.is_dead
            || matches!(victim.gamemode, 1 | 3)
            || victim.invulnerability_timer > 0.0
            || (victim.god_mode && cause != crate::features::player::DeathCause::Void)
        {
            return false;
        }
        (
            DimensionId::from_u8(victim.dimension),
            victim.world_id,
            Vec3::new(victim.x, victim.y, victim.z),
        )
    };
    if attacker_id != 0
        && matches!(
            cause,
            crate::features::player::DeathCause::Player
                | crate::features::player::DeathCause::Projectile
        )
        && core.api.teams.are_allies_no_ff(attacker_id, victim_id)
    {
        return false;
    }
    let world_rules = core.worlds.rules(victim_world_id);
    if cause == crate::features::player::DeathCause::Player && world_rules.pvp == Some(false) {
        return false;
    }
    if cause == crate::features::player::DeathCause::Fall
        && world_rules.fall_damage == Some(false)
    {
        return false;
    }
    let region_flags = core.api.regions.effective_flags_at_point(victim_dim, victim_pos);
    if cause == crate::features::player::DeathCause::Player && region_flags.pvp == Some(false) {
        return false;
    }
    if cause == crate::features::player::DeathCause::Fall
        && region_flags.fall_damage == Some(false)
    {
        return false;
    }
    let mut damage_event = super::api::ServerEvent::PlayerDamage(super::api::PlayerDamageEvent {
        victim_id,
        attacker_id: (attacker_id != 0).then_some(attacker_id),
        cause,
        damage: amount,
        knockback_x,
        knockback_z,
        cancelled: false,
    });
    if !core.dispatch_event(&mut damage_event) {
        return false;
    }
    let (amount, knockback_x, knockback_z) = match damage_event {
        super::api::ServerEvent::PlayerDamage(ev) => (ev.damage, ev.knockback_x, ev.knockback_z),
        _ => (amount, knockback_x, knockback_z),
    };
    if !amount.is_finite() || amount <= 0.0 {
        return false;
    }
    let attacker_name = if attacker_id != 0 {
        core.players.get(&attacker_id).map(|a| a.nickname.clone())
    } else {
        None
    };
    let Some(victim) = core.players.get_mut(&victim_id) else {
        return false;
    };
    if victim.is_dead || matches!(victim.gamemode, 1 | 3) {
        return false;
    }

    let armor = if matches!(
        cause,
        crate::features::player::DeathCause::Mob
            | crate::features::player::DeathCause::Player
            | crate::features::player::DeathCause::Projectile
            | crate::features::player::DeathCause::Explosion
    ) {
        victim
            .inventory
            .armor
            .iter()
            .flatten()
            .map(|stack| stack.block.armor_defense())
            .sum::<f32>()
            .clamp(0.0, 20.0)
    } else {
        0.0
    };
    let shield_front = attacker_pos.is_some_and(|position| {
        let facing = Vec3::new(victim.yaw.cos(), 0.0, victim.yaw.sin());
        let toward_attacker = Vec3::new(position.x - victim.x, 0.0, position.z - victim.z);
        victim.is_blocking
            && victim
                .inventory
                .offhand
                .is_some_and(|stack| stack.block.is_shield())
            && facing.dot(toward_attacker.normalized()) > 0.35
    });
    let applied = if shield_front {
        0.0
    } else {
        amount * (1.0 - (armor * 0.04).min(0.8))
    };
    if applied <= 0.0 {
        return false;
    }

    victim.health = (victim.health - applied).max(0.0);
    victim.invulnerability_timer = 0.45;
    if let Some(name) = attacker_name {
        victim.last_attacker_name = Some(name);
        victim.last_attacker_timer = 8.0;
    } else if matches!(
        cause,
        crate::features::player::DeathCause::Mob | crate::features::player::DeathCause::Projectile
    ) {
        victim.last_attacker_name = None;
        victim.last_attacker_timer = 0.0;
    }
    let died = victim.health <= 0.0;

    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerHurt {
        victim_id,
        attacker_id,
        damage: applied,
        knockback_x,
        knockback_z,
    }));
    if !died && (knockback_x.abs() > 0.0 || knockback_z.abs() > 0.0) {
        core.grant_knockback_credit(victim_id, 4.0, 2.0);
    }
    core.send_vitals(victim_id);
    if died {
        handle_player_death(core, victim_id, cause);
    }
    true
}

pub(super) fn handle_attack_player(
    core: &mut ServerCore,
    attacker_id: u32,
    target_id: u32,
) -> bool {
    if attacker_id == target_id {
        return false;
    }
    if core.api.teams.are_allies_no_ff(attacker_id, target_id) {
        return false;
    }
    let Some(attacker) = core.players.get(&attacker_id) else {
        return false;
    };
    let Some(target) = core.players.get(&target_id) else {
        return false;
    };
    let pvp_enabled = core
        .worlds
        .rules(attacker.world_id)
        .pvp
        .unwrap_or(core.config.pvp);
    if !pvp_enabled
        || attacker.is_dead
        || target.is_dead
        || matches!(attacker.gamemode, 1 | 3)
        || matches!(target.gamemode, 1 | 3)
        || target.god_mode
        || attacker.dimension != target.dimension
        || attacker.world_id != target.world_id
        || attacker.attack_cooldown > 0.0
    {
        return false;
    }

    let attacker_pos = Vec3::new(attacker.x, attacker.y, attacker.z);
    let target_pos = Vec3::new(target.x, target.y, target.z);
    let attacker_dim = DimensionId::from_u8(attacker.dimension);
    if !core.config.spawn_protection_pvp
        && (super::inventory_use::is_pos_in_spawn_protection(
            core,
            attacker_dim,
            attacker_pos.floor_to_ivec(),
        ) || super::inventory_use::is_pos_in_spawn_protection(
            core,
            attacker_dim,
            target_pos.floor_to_ivec(),
        ))
    {
        return false;
    }
    let attacker_world_id = attacker.world_id;
    let held_block = attacker.held_block();
    let delta = target_pos - attacker_pos;
    let distance = delta.length();
    if distance > 4.5 || distance < 0.001 {
        return false;
    }
    if core.is_segment_blocked_by_portal(attacker_dim, attacker_pos, target_pos) {
        return false;
    }
    if let Some((storage, dimension)) = core.world_storage(attacker_world_id) {
        let blocked_distance = super::entities_tick::raycast_server_world_dist(
            storage,
            dimension,
            attacker_pos,
            delta,
            distance,
        );
        if blocked_distance + 0.15 < distance {
            return false;
        }
    }

    let damage = held_block.map_or(1.0, BlockId::attack_damage);
    let (knockback_x, knockback_z) = (delta.x / distance * 0.45, delta.z / distance * 0.45);
    if let Some(player) = core.players.get_mut(&attacker_id) {
        player.attack_cooldown = 0.5;
    }
    let tool_cost = held_block.map_or(0, |block| {
        if block.is_sword() {
            1
        } else if block.is_damageable() {
            2
        } else {
            0
        }
    });
    if tool_cost > 0 {
        let _ = super::inventory_auth::damage_held_tool(core, attacker_id, tool_cost);
    }
    core.apply_player_damage(
        target_id,
        attacker_id,
        damage,
        knockback_x,
        knockback_z,
        crate::features::player::DeathCause::Player,
        Some(attacker_pos),
    )
}

pub(super) fn tick_player_vitals(core: &mut ServerCore, dt: f32) {
    if !dt.is_finite() || dt <= 0.0 {
        return;
    }

    let mut damage_events = Vec::new();
    let mut changed_vitals = Vec::new();
    for player in core.players.values_mut() {
        if player.is_dead {
            continue;
        }
        let before = (
            player.health,
            player.hunger,
            player.saturation,
            player.exhaustion,
            player.air,
            player.fire_timer > 0.0,
            (player.fire_timer * 4.0).ceil() as u32,
        );
        player.invulnerability_timer = (player.invulnerability_timer - dt).max(0.0);
        player.attack_cooldown = (player.attack_cooldown - dt).max(0.0);
        if player.last_attacker_timer > 0.0 {
            player.last_attacker_timer = (player.last_attacker_timer - dt).max(0.0);
            if player.last_attacker_timer == 0.0 {
                player.last_attacker_name = None;
            }
        }
        if player.jump_boost_timer > 0.0 {
            player.jump_boost_timer = (player.jump_boost_timer - dt).max(0.0);
            if player.jump_boost_timer == 0.0 {
                player.jump_boost_amplifier = None;
            }
        }
        if matches!(player.gamemode, 1 | 3) {
            let eye_offset = if player.is_sneaking {
                crate::features::physics::CROUCH_EYE_OFFSET
            } else {
                STANDING_EYE_OFFSET
            };
            player.health = player.max_health;
            player.hunger = player.max_hunger;
            player.saturation = 5.0f32.min(player.max_hunger);
            player.exhaustion = 0.0;
            player.air = player.max_air;
            player.starvation_timer = 0.0;
            player.heal_timer = 0.0;
            player.drowning_timer = 0.0;
            player.lava_timer = 0.0;
            player.cactus_timer = 0.0;
            player.fire_timer = 0.0;
            player.fire_damage_timer = 0.0;
            player.void_timer = 0.0;
            player.fall_distance = 0.0;
            player.last_tick_x = player.x;
            player.last_tick_y = player.y - eye_offset;
            player.last_tick_z = player.z;
            if before != (
                player.health,
                player.hunger,
                player.saturation,
                player.exhaustion,
                player.air,
                player.fire_timer > 0.0,
                (player.fire_timer * 4.0).ceil() as u32,
            ) {
                changed_vitals.push(player.id);
            }
            continue;
        }

        let (storage, dimension) = if player.world_id <= 1 {
            (&core.world, DimensionId::from_u8(player.dimension))
        } else if let Some(dw) = core.worlds.get(player.world_id) {
            (&dw.storage, dw.env)
        } else {
            (&core.world, DimensionId::from_u8(player.dimension))
        };
        let world_rules = core.worlds.rules(player.world_id);
        let eye_pos = Vec3::new(player.x, player.y, player.z);
        let eye_block = storage.get_block(dimension, eye_pos.floor_to_ivec());
        let eye_offset = if player.is_sneaking {
            crate::features::physics::CROUCH_EYE_OFFSET
        } else {
            STANDING_EYE_OFFSET
        };
        let height = if player.is_sneaking {
            crate::features::physics::CROUCH_HEIGHT
        } else {
            crate::features::physics::STANDING_HEIGHT
        };
        let feet_now = player.y - eye_offset;
        let feet_pos = Vec3::new(player.x, feet_now, player.z);
        let feet_block = storage.get_block(dimension, feet_pos.floor_to_ivec());
        let supported = super::movement_auth::is_player_supported(storage, dimension, eye_pos, feet_now);
        let in_safe_medium = super::movement_auth::aabb_touches_safe_medium(
            storage,
            dimension,
            eye_pos,
            feet_now - 0.35,
            height + 0.35,
        );

        let hunger_disabled = world_rules.hunger_drain == Some(false)
            || core.api.regions.effective_flags_at_point(dimension, eye_pos).hunger == Some(false);
        if !hunger_disabled {
            let moved = (player.x - player.last_tick_x).abs() > 0.001
                || (player.z - player.last_tick_z).abs() > 0.001;
            player.exhaustion += if player.is_sprinting {
                0.18 * dt
            } else if moved {
                0.04 * dt
            } else {
                0.01 * dt
            };
            while player.exhaustion >= 4.0 {
                player.exhaustion -= 4.0;
                if player.saturation > 0.0 {
                    player.saturation = (player.saturation - 1.0).max(0.0);
                } else {
                    player.hunger = (player.hunger - 1.0).max(0.0);
                }
            }
        }

        if player.god_mode {
            player.air = player.max_air;
            player.drowning_timer = 0.0;
            player.fire_timer = 0.0;
            player.fire_damage_timer = 0.0;
            player.lava_timer = 0.0;
            player.cactus_timer = 0.0;
            player.starvation_timer = 0.0;
        } else {
            if matches!(eye_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass) {
                player.air = (player.air - (player.max_air / 15.0) * dt).max(0.0);
                if player.air <= 0.0 {
                    player.drowning_timer += dt;
                    if player.drowning_timer >= 1.0 {
                        player.drowning_timer -= 1.0;
                        damage_events.push((
                            player.id,
                            2.0,
                            crate::features::player::DeathCause::Drowning,
                            None,
                        ));
                    }
                } else {
                    player.drowning_timer = 0.0;
                }
            } else {
                player.drowning_timer = 0.0;
                player.air = (player.air + 20.0 * dt).min(player.max_air);
            }

            let body_block = storage.get_block(
                dimension,
                Vec3::new(player.x, (feet_now + player.y) * 0.5, player.z).floor_to_ivec(),
            );
            let in_water_body = matches!(feet_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass)
                || matches!(body_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass)
                || matches!(eye_block, BlockId::Water | BlockId::Kelp | BlockId::Seagrass);
            let in_lava = feet_block == BlockId::Lava
                || body_block == BlockId::Lava
                || eye_block == BlockId::Lava;

            if in_lava {
                player.fire_timer = 5.0;
                player.lava_timer += dt;
                if player.lava_timer >= 0.5 {
                    player.lava_timer -= 0.5;
                    damage_events.push((
                        player.id,
                        4.0,
                        crate::features::player::DeathCause::Lava,
                        None,
                    ));
                }
            } else {
                player.lava_timer = 0.0;
            }
            if in_water_body && !in_lava {
                player.fire_timer = 0.0;
                player.fire_damage_timer = 0.0;
            } else if player.fire_timer > 0.0 {
                player.fire_timer = (player.fire_timer - dt).max(0.0);
                player.fire_damage_timer += dt;
                if player.fire_damage_timer >= 1.0 {
                    player.fire_damage_timer -= 1.0;
                    damage_events.push((
                        player.id,
                        1.0,
                        crate::features::player::DeathCause::Fire,
                        None,
                    ));
                }
            } else {
                player.fire_damage_timer = 0.0;
            }

            // Cactus contact damage: check slightly expanded player AABB so brushing sides or standing on top hurts.
            let contact_r = crate::features::physics::PLAYER_HALF_WIDTH + 0.08;
            let min_bx = (player.x - contact_r).floor() as i32;
            let max_bx = (player.x + contact_r).floor() as i32;
            let min_by = (feet_now - 0.08).floor() as i32;
            let max_by = (feet_now + height + 0.04).floor() as i32;
            let min_bz = (player.z - contact_r).floor() as i32;
            let max_bz = (player.z + contact_r).floor() as i32;
            let mut touching_cactus = false;
            'cactus_scan: for bx in min_bx..=max_bx {
                for by in min_by..=max_by {
                    for bz in min_bz..=max_bz {
                        if storage.get_block(dimension, IVec3::new(bx, by, bz)) == BlockId::Cactus {
                            touching_cactus = true;
                            break 'cactus_scan;
                        }
                    }
                }
            }
            if touching_cactus {
                if player.cactus_timer <= 0.0 {
                    player.cactus_timer = 0.5;
                    damage_events.push((
                        player.id,
                        1.0,
                        crate::features::player::DeathCause::Cactus,
                        None,
                    ));
                } else {
                    player.cactus_timer = (player.cactus_timer - dt).max(0.0);
                }
            } else {
                player.cactus_timer = (player.cactus_timer - dt).max(0.0);
            }
        }

        let void_kill_y = world_rules.void_kill_y.unwrap_or(-16.0);
        if player.y < void_kill_y {
            player.void_timer += dt;
            if player.void_timer >= 1.0 {
                player.void_timer -= 1.0;
                damage_events.push((
                    player.id,
                    4.0,
                    crate::features::player::DeathCause::Void,
                    None,
                ));
            }
        } else {
            player.void_timer = 0.0;
        }

        let (player_cx, player_cz, _, _) =
            crate::features::world::World::world_to_chunk(player.x.floor() as i32, player.z.floor() as i32);
        let chunk_loaded = storage.has_chunk(dimension, player_cx, player_cz);
        if let Some(dmg) = super::movement_auth::advance_fall_tracking(
            &mut player.fall_distance,
            player.last_tick_y,
            feet_now,
            matches!(player.gamemode, 1 | 3) || player.allow_fly || player.god_mode || in_safe_medium,
            chunk_loaded,
            supported,
            false,
            player.jump_boost_amplifier,
        ) {
            damage_events.push((
                player.id,
                dmg,
                crate::features::player::DeathCause::Fall,
                None,
            ));
        }

        if player.hunger >= 18.0 && player.health < player.max_health {
            player.heal_timer += dt;
            if player.heal_timer >= 4.0 {
                player.heal_timer -= 4.0;
                player.health = (player.health + 1.0).min(player.max_health);
                player.exhaustion += 4.0;
            }
        } else {
            player.heal_timer = 0.0;
        }
        if !hunger_disabled && player.hunger <= 0.0 && !player.god_mode {
            player.starvation_timer += dt;
            if player.starvation_timer >= 4.0 {
                player.starvation_timer -= 4.0;
                damage_events.push((
                    player.id,
                    1.0,
                    crate::features::player::DeathCause::Starvation,
                    None,
                ));
            }
        } else {
            player.starvation_timer = 0.0;
        }

        player.last_tick_x = player.x;
        player.last_tick_y = feet_now;
        player.last_tick_z = player.z;
        if before != (
            player.health,
            player.hunger,
            player.saturation,
            player.exhaustion,
            player.air,
            player.fire_timer > 0.0,
            (player.fire_timer * 4.0).ceil() as u32,
        ) {
            changed_vitals.push(player.id);
        }
    }

    for (victim_id, amount, cause, attacker_pos) in damage_events {
        core.apply_player_damage(victim_id, 0, amount, 0.0, 0.0, cause, attacker_pos);
        changed_vitals.retain(|&id| id != victim_id);
    }
    for player_id in changed_vitals {
        core.send_vitals(player_id);
    }
}

pub(super) fn handle_player_respawn(
    core: &mut ServerCore,
    player_id: u32,
) -> Option<(f32, f32, f32, u8)> {
    let (is_dead, spawn_point, yaw) = {
        let p = core.players.get(&player_id)?;
        (p.is_dead, p.spawn_point, p.yaw)
    };
    if !is_dead {
        return None;
    }

    let mut clear_spawn_point = false;
    let (rx, ry, rz) = if let Some((bx, by, bz)) = spawn_point {
        core.world
            .ensure_chunk_sync(DimensionId::Overworld, bx >> 4, bz >> 4);
        if core
            .world
            .get_block(DimensionId::Overworld, IVec3::new(bx, by, bz))
            == BlockId::Bed
        {
            (
                bx as f32 + 0.5,
                by as f32 + 1.0 + STANDING_EYE_OFFSET,
                bz as f32 + 0.5,
            )
        } else {
            clear_spawn_point = true;
            core.config.spawn_pos
        }
    } else {
        core.config.spawn_pos
    };

    let mut respawn_event = super::api::ServerEvent::PlayerRespawn(
        super::api::PlayerRespawnEvent {
            player_id,
            dimension: DimensionId::Overworld,
            pos: Vec3::new(rx, ry, rz),
        },
    );
    core.dispatch_event(&mut respawn_event);
    let (respawn_dim, rx, ry, rz) = match respawn_event {
        super::api::ServerEvent::PlayerRespawn(ev)
            if ev.pos.x.is_finite() && ev.pos.y.is_finite() && ev.pos.z.is_finite() =>
        {
            (ev.dimension, ev.pos.x, ev.pos.y, ev.pos.z)
        }
        _ => (DimensionId::Overworld, rx, ry, rz),
    };
    let respawn_dim_u8 = respawn_dim.to_u8();

    if let Some(p) = core.players.get_mut(&player_id) {
        p.is_dead = false;
        p.health = p.max_health;
        p.death_cause = crate::features::player::DeathCause::Unknown;
        p.hunger = p.max_hunger;
        p.saturation = 5.0f32.min(p.max_hunger);
        p.exhaustion = 0.0;
        p.air = p.max_air;
        p.invulnerability_timer = 0.0;
        p.attack_cooldown = 0.0;
        p.jump_boost_amplifier = None;
        p.jump_boost_timer = 0.0;
        p.starvation_timer = 0.0;
        p.heal_timer = 0.0;
        p.drowning_timer = 0.0;
        p.lava_timer = 0.0;
        p.cactus_timer = 0.0;
        p.fire_timer = 0.0;
        p.fire_damage_timer = 0.0;
        p.void_timer = 0.0;
        p.fall_distance = 0.0;
        p.last_tick_y = ry - STANDING_EYE_OFFSET;
        p.dimension = respawn_dim_u8;
        if p.world_id <= 1 {
            p.world_id = u16::from(respawn_dim_u8);
        }
        p.x = rx;
        p.y = ry;
        p.z = rz;
        p.pitch = 0.0;
        p.is_sneaking = false;
        p.is_sprinting = false;
        p.is_blocking = false;
        if clear_spawn_point {
            p.spawn_point = None;
        }
    }
    let respawn_pos = Vec3::new(rx, ry, rz);
    core.api
        .player_last_block
        .insert(player_id, (respawn_dim, respawn_pos.floor_to_ivec()));
    let _ = core
        .api
        .regions
        .update_player_regions(player_id, respawn_dim, respawn_pos);
    core.reset_player_movement_state(player_id, (rx, ry, rz));
    core.emit_teleport(player_id, rx, ry, rz, respawn_dim_u8);
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerState {
        player_id,
        is_dead: false,
        dimension: respawn_dim_u8,
    }));
    core.send_vitals(player_id);
    core.emit(ServerOutgoing::Broadcast(ServerPacket::PlayerPositions {
        updates: vec![PlayerPosUpdate {
            id: player_id,
            x: rx,
            y: ry,
            z: rz,
            yaw,
            pitch: 0.0,
            is_sneaking: false,
            is_sprinting: false,
            dimension: respawn_dim_u8,
            is_dead: false,
        }],
    }));

    Some((rx, ry, rz, respawn_dim_u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::server::{OpsStore, PermissionLevel, ServerCoreConfig, WorldPersistence};

    fn test_core() -> ServerCore {
        let cfg = ServerCoreConfig {
            level_seed: 133742,
            motd: String::new(),
            max_players: 8,
            pvp: true,
            default_gamemode: 0,
            force_gamemode: false,
            op_permission_level: PermissionLevel::Owner,
            allow_spawn_command: false,
            difficulty: "normal".to_string(),
            view_distance: 4,
            spawn_pos: (8.5, 50.0, 8.5),
            spawn_protection_pvp: true,
            level_name: "test".to_string(),
            auto_save_interval_secs: 60,
            skeleton_arrows_pickup: true,
            arrow_despawn_seconds: 30.0,
            ..ServerCoreConfig::default()
        };
        ServerCore::new(
            cfg,
            OpsStore::memory(PermissionLevel::Owner),
            WorldPersistence::Memory,
        )
    }

    #[test]
    fn death_is_idempotent_blocks_actions_and_respawn_respects_bed_or_spawn() {
        let mut core = test_core();
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Bed);
        core.add_player(1, "Alice".to_string(), Some(0), false, (12.5, 43.0, 12.5), 1);
        core.set_player_spawn_point(1, Some((12, 42, 12)));

        // Alive player cannot trigger respawn.
        assert!(core.handle_player_respawn(1).is_none());

        // Death transitions once and ignores duplicates.
        assert!(core.handle_player_death(
            1,
            crate::features::player::DeathCause::Fall,
        ));
        assert!(!core.handle_player_death(
            1,
            crate::features::player::DeathCause::Unknown,
        ));
        assert!(core.is_player_dead(1));
        let out = core.drain_outgoing();
        assert!(matches!(
            out.iter().find(|out| matches!(
                out,
                ServerOutgoing::Broadcast(ServerPacket::PlayerState { player_id: 1, .. })
            )).unwrap(),
            ServerOutgoing::Broadcast(ServerPacket::PlayerState {
                player_id: 1,
                is_dead: true,
                dimension: 1
            })
        ));
        assert!(matches!(
            out.iter().find(|out| matches!(
                out,
                ServerOutgoing::Broadcast(ServerPacket::ChatMessage { .. })
            )).unwrap(),
            ServerOutgoing::Broadcast(ServerPacket::ChatMessage { text, .. })
                if text == "Alice died from fall damage"
        ));

        // Dead player cannot modify blocks or ignite portals.
        assert!(core
            .handle_block_change(1, 1, 12, 40, 12, BlockId::Dirt.to_u8())
            .is_err());
        assert!(core.handle_portal_ignite_request(1, 1, 12, 40, 12).is_err());

        // Respawn restores Overworld at intact Bed.
        let respawn = core.handle_player_respawn(1).unwrap();
        assert_eq!(respawn, (12.5, 43.0 + STANDING_EYE_OFFSET, 12.5, 0));
        assert!(!core.is_player_dead(1));
        let out2 = core.drain_outgoing();
        assert!(out2.iter().any(|o| matches!(
            o,
            ServerOutgoing::ToPlayer(1, ServerPacket::Teleport { dimension: 0, .. })
        )));
        assert!(out2.iter().any(|o| matches!(
            o,
            ServerOutgoing::Broadcast(ServerPacket::PlayerState {
                player_id: 1,
                is_dead: false,
                dimension: 0
            })
        )));

        // Breaking the bed causes next respawn to fall back to config.spawn_pos.
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(12, 42, 12), BlockId::Air);
        assert!(core.handle_player_death(
            1,
            crate::features::player::DeathCause::Unknown,
        ));
        let respawn2 = core.handle_player_respawn(1).unwrap();
        assert_eq!(respawn2, (8.5, 50.0, 8.5, 0));
        assert_eq!(core.players.get(&1).unwrap().spawn_point, None);
    }

    #[test]
    fn attack_uses_server_weapon_damage_cooldown_and_line_of_sight() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (0.5, 60.0, 0.5), 0);
        core.add_player(2, "Bob".to_string(), Some(0), false, (2.5, 60.0, 0.5), 0);
        core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
            Some(ItemStack::new(BlockId::WoodenSword, 1));

        assert!(core.handle_attack_player(1, 2));
        assert_eq!(core.players[&2].health, 14.0);
        assert!(!core.handle_attack_player(1, 2));

        core.players.get_mut(&1).unwrap().attack_cooldown = 0.0;
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(1, 60, 0), BlockId::Stone);
        assert!(!core.handle_attack_player(1, 2));
        assert_eq!(core.players[&2].health, 14.0);
    }

    #[test]
    fn lethal_server_damage_drops_and_clears_survival_inventory() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        core.players.get_mut(&1).unwrap().inventory.hotbar[0] =
            Some(ItemStack::new(BlockId::Dirt, 5));

        assert!(core.apply_player_damage(
            1,
            0,
            100.0,
            0.0,
            0.0,
            crate::features::player::DeathCause::Explosion,
            None,
        ));
        assert!(core.is_player_dead(1));
        assert_eq!(core.players[&1].health, 0.0);
        assert!(core.players[&1].inventory.hotbar.iter().all(Option::is_none));
        assert!(core.entities.items.iter().any(|item| {
            item.block == BlockId::Dirt && item.count == 5
        }));
    }

    #[test]
    fn server_ticks_underwater_damage_and_syncs_vitals() {
        let mut core = test_core();
        core.world.ensure_chunk_sync(DimensionId::Overworld, 0, 0);
        core.world
            .set_block(DimensionId::Overworld, IVec3::new(8, 60, 8), BlockId::Water);
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        {
            let player = core.players.get_mut(&1).unwrap();
            player.air = 0.0;
            player.drowning_timer = 0.95;
        }

        core.tick(0.1);

        assert_eq!(core.players[&1].health, 18.0);
        assert!(core.drain_outgoing().iter().any(|event| matches!(
            event,
            ServerOutgoing::ToPlayer(
                1,
                ServerPacket::PlayerVitalsSync { health: 18.0, air: 0.0, .. }
            )
        )));
    }

    #[test]
    fn jump_boost_expires_but_infinite_effect_remains_active() {
        let mut core = test_core();
        core.add_player(1, "Alice".to_string(), Some(0), false, (8.5, 60.0, 8.5), 0);
        core.add_player(2, "Bob".to_string(), Some(0), false, (9.5, 60.0, 8.5), 0);
        core.add_player(3, "Charlie".to_string(), Some(0), false, (10.5, 60.0, 8.5), 0);
        core.set_player_jump_boost(1, Some(0), 0.1);
        core.set_player_jump_boost(2, Some(1), -1.0);
        core.set_player_jump_boost(3, Some(2), 0.0);

        core.tick(0.2);

        assert_eq!(core.players[&1].jump_boost_amplifier, None);
        assert_eq!(core.players[&1].jump_boost_timer, 0.0);
        assert_eq!(core.players[&2].jump_boost_amplifier, Some(1));
        assert_eq!(core.players[&2].jump_boost_timer, -1.0);
        assert_eq!(core.players[&3].jump_boost_amplifier, None);
    }
}
