//! Chest & furnace inventories, smelting recipes, fuel burn durations, and tick progress.
//! Mutates `FurnaceData` state via `tick(dt)` inside the world simulation step.

use crate::core::math::IVec3;
use crate::features::player::ItemStack;
use crate::features::blocks::BlockId;

pub const SMELT_DURATION: f32 = 10.0;

/// Returns the fuel burn time in seconds for a given block or item.
pub fn fuel_burn_time(block: BlockId) -> Option<f32> {
    match block {
        BlockId::CoalBlock => Some(720.0),
        BlockId::CoalOre => Some(80.0),
        BlockId::Wood
        | BlockId::SpruceWood
        | BlockId::JungleWood
        | BlockId::BirchWood
        | BlockId::Planks
        | BlockId::SprucePlanks
        | BlockId::JunglePlanks
        | BlockId::BirchPlanks
        | BlockId::WoodenStairs
        | BlockId::SpruceStairs
        | BlockId::JungleStairs
        | BlockId::BirchStairs
        | BlockId::CraftingTable
        | BlockId::Chest => Some(15.0),
        BlockId::WoodenSlab | BlockId::SpruceSlab | BlockId::JungleSlab | BlockId::BirchSlab => {
            Some(7.5)
        }
        BlockId::Door
        | BlockId::WoodenPickaxe
        | BlockId::WoodenAxe
        | BlockId::WoodenShovel
        | BlockId::WoodenSword
        | BlockId::WoodenHoe => Some(10.0),
        BlockId::Stick
        | BlockId::Sapling
        | BlockId::SpruceSapling
        | BlockId::JungleSapling
        | BlockId::BirchSapling => Some(5.0),
        BlockId::Leaves
        | BlockId::SnowLeaves
        | BlockId::CherryLeaves
        | BlockId::AutumnLeaves
        | BlockId::SpruceLeaves
        | BlockId::JungleLeaves
        | BlockId::BirchLeaves => Some(2.0),
        _ => None,
    }
}

/// Returns the output block/item produced by smelting the input block.
pub fn smelting_result(input: BlockId) -> Option<BlockId> {
    if let Some(res) = crate::engine::modding::get_custom_smelting(input) {
        return Some(res);
    }
    match input {
        BlockId::RawPorkchop => Some(BlockId::CookedPorkchop),
        BlockId::RawBeef => Some(BlockId::CookedBeef),
        BlockId::RawChicken => Some(BlockId::CookedChicken),
        BlockId::RawCod => Some(BlockId::CookedCod),
        BlockId::RawSalmon => Some(BlockId::CookedSalmon),
        BlockId::Kelp => Some(BlockId::DriedKelp),
        BlockId::Potato => Some(BlockId::BakedPotato),
        BlockId::Sand => Some(BlockId::Glass),
        BlockId::IronOre => Some(BlockId::IronOunce),
        BlockId::GoldOre => Some(BlockId::GoldOunce),
        BlockId::EmeraldOre => Some(BlockId::Emerald),
        BlockId::Wood | BlockId::SpruceWood | BlockId::JungleWood | BlockId::BirchWood => {
            Some(BlockId::CoalOre)
        }
        BlockId::Cobblestone => Some(BlockId::Stone),
        BlockId::DarkCobblestone => Some(BlockId::DarkStone),
        BlockId::BlackCobblestone => Some(BlockId::BlackStone),
        BlockId::Stone => Some(BlockId::SmoothStone),
        BlockId::ClayBall => Some(BlockId::Brick),
        _ => None,
    }
}

/// Data stored for an individual chest tile entity (27 inventory slots).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChestData {
    pub items: [Option<ItemStack>; 27],
}

/// Visual lid animation state for an active chest in the loaded world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChestAnimState {
    pub openness: f32,
    pub facing_yaw: f32,
}

impl ChestAnimState {
    /// Returns lid pitch in radians (`0..=PI/2`) using Minecraft-style cubic ease-out.
    #[inline]
    pub fn lid_angle_rad(&self) -> f32 {
        let inv = 1.0 - self.openness.clamp(0.0, 1.0);
        (1.0 - inv * inv * inv) * std::f32::consts::FRAC_PI_2
    }
}

fn generate_chest_loot<const N: usize>(
    seed: u32,
    pos: IVec3,
    loot_table: &[(BlockId, u8, u8); N],
) -> ChestData {
    let mut chest = ChestData::new();
    let mut rng = (seed as u64)
        ^ (pos.x as u32 as u64).wrapping_mul(0x9E37_79B1_85EB_CA87)
        ^ (pos.y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (pos.z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    let mut next_rand = || {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (rng >> 32) as u32
    };
    let mut selected = [false; N];

    for _ in 0..8.min(N) {
        let mut index = next_rand() as usize % N;
        while selected[index] {
            index = (index + 1) % N;
        }
        selected[index] = true;
        let (block, min_count, max_count) = loot_table[index];
        let count = min_count + (next_rand() % (u32::from(max_count - min_count) + 1)) as u8;
        let max_dur = block.max_durability();
        if max_dur > 0 {
            let max_allowed = ((u32::from(max_dur) * 80) / 100).max(1) as u16;
            let min_allowed = ((u32::from(max_dur) * 25) / 100)
                .max(1)
                .min(u32::from(max_allowed)) as u16;
            let span = u32::from(max_allowed - min_allowed) + 1;
            for _ in 0..count {
                let dur = min_allowed + (next_rand() % span) as u16;
                chest.add_stack(ItemStack::with_durability(block, 1, dur));
            }
        } else {
            chest.add_item(block, count);
        }
    }
    chest
}

/// Thematic loot table selector for naturally generated chests across biomes and structures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChestLootKind {
    House,
    Blacksmith,
    Shipwreck,
    Dungeon,
    Ruin,
    Castle,
    FloatingIsland,
    RetherFortress,
    RetherCastle,
}

impl ChestData {
    pub fn new() -> Self {
        Self {
            items: [None; 27],
        }
    }

    /// Generates randomized starter/village house loot for cabin and cottage chests.
    pub fn generate_house_loot(seed: u32, pos: IVec3) -> Self {
        generate_chest_loot(
            seed,
            pos,
            &[
                (BlockId::Apple, 2, 6),
                (BlockId::CookedPorkchop, 1, 4),
                (BlockId::RawBeef, 1, 3),
                (BlockId::Bread, 1, 5),
                (BlockId::IronIngot, 1, 5),
                (BlockId::CoalOre, 2, 8),
                (BlockId::Torch, 2, 8),
                (BlockId::Stick, 3, 12),
                (BlockId::Emerald, 1, 3),
                (BlockId::Planks, 4, 16),
                (BlockId::StonePickaxe, 1, 1),
                (BlockId::StoneAxe, 1, 1),
                (BlockId::StoneSword, 1, 1),
                (BlockId::WoodenPickaxe, 1, 1),
                (BlockId::Carrot, 1, 5),
                (BlockId::Potato, 1, 5),
            ],
        )
    }

    /// Generates village blacksmith forge loot (Emeralds, Iron, Obsidian/Stone, Bread, Tools).
    pub fn generate_blacksmith_loot(seed: u32, pos: IVec3) -> Self {
        generate_chest_loot(
            seed,
            pos,
            &[
                (BlockId::Emerald, 1, 6),
                (BlockId::IronIngot, 2, 7),
                (BlockId::Bread, 1, 4),
                (BlockId::GoldIngot, 1, 3),
                (BlockId::Apple, 2, 5),
                (BlockId::Obsidian, 1, 4),
                (BlockId::Stone, 3, 12),
                (BlockId::IronPickaxe, 1, 1),
                (BlockId::IronSword, 1, 1),
                (BlockId::IronAxe, 1, 1),
                (BlockId::Diamond, 1, 2),
                (BlockId::CoalOre, 2, 8),
                (BlockId::Torch, 2, 8),
                (BlockId::CookedBeef, 1, 4),
            ],
        )
    }

    /// Generates guaranteed non-empty thematic loot for any natural structure chest.
    pub fn generate_for_kind(seed: u32, pos: IVec3, kind: ChestLootKind) -> Self {
        match kind {
            ChestLootKind::House => Self::generate_house_loot(seed, pos),
            ChestLootKind::Blacksmith => Self::generate_blacksmith_loot(seed, pos),
            ChestLootKind::Shipwreck => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::Emerald, 2, 6),
                    (BlockId::GoldIngot, 2, 6),
                    (BlockId::IronIngot, 2, 8),
                    (BlockId::Diamond, 1, 2),
                    (BlockId::RawCod, 2, 6),
                    (BlockId::RawSalmon, 2, 5),
                    (BlockId::Kelp, 4, 12),
                    (BlockId::CoalOre, 3, 10),
                    (BlockId::SprucePlanks, 6, 16),
                    (BlockId::IronSword, 1, 1),
                    (BlockId::FishingRod, 1, 1),
                    (BlockId::Bread, 2, 6),
                ],
            ),
            ChestLootKind::Dungeon => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::IronIngot, 2, 7),
                    (BlockId::GoldIngot, 1, 5),
                    (BlockId::Diamond, 1, 2),
                    (BlockId::Emerald, 1, 4),
                    (BlockId::CoalOre, 4, 12),
                    (BlockId::Torch, 6, 16),
                    (BlockId::RustStone, 4, 12),
                    (BlockId::IronPickaxe, 1, 1),
                    (BlockId::Bread, 2, 6),
                    (BlockId::Bone, 2, 8),
                    (BlockId::StringItem, 2, 6),
                    (BlockId::DarkCobblestone, 6, 16),
                ],
            ),
            ChestLootKind::Ruin => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::Emerald, 1, 4),
                    (BlockId::GoldIngot, 1, 4),
                    (BlockId::IronIngot, 2, 6),
                    (BlockId::MossyCobblestone, 4, 12),
                    (BlockId::CoalOre, 3, 9),
                    (BlockId::Torch, 4, 10),
                    (BlockId::StoneSword, 1, 1),
                    (BlockId::IronPickaxe, 1, 1),
                    (BlockId::Bread, 2, 5),
                    (BlockId::Apple, 2, 6),
                    (BlockId::Arrow, 4, 14),
                    (BlockId::Flint, 2, 6),
                ],
            ),
            ChestLootKind::Castle => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::Diamond, 1, 4),
                    (BlockId::Emerald, 3, 9),
                    (BlockId::GoldIngot, 3, 8),
                    (BlockId::IronIngot, 4, 10),
                    (BlockId::IronChestplate, 1, 1),
                    (BlockId::IronHelmet, 1, 1),
                    (BlockId::IronSword, 1, 1),
                    (BlockId::Bow, 1, 1),
                    (BlockId::Arrow, 8, 20),
                    (BlockId::CookedBeef, 3, 8),
                    (BlockId::Torch, 6, 16),
                    (BlockId::Obsidian, 2, 5),
                ],
            ),
            ChestLootKind::FloatingIsland => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::Emerald, 4, 12),
                    (BlockId::Diamond, 2, 5),
                    (BlockId::GoldIngot, 3, 9),
                    (BlockId::Obsidian, 2, 6),
                    (BlockId::IronIngot, 4, 10),
                    (BlockId::DiamondPickaxe, 1, 1),
                    (BlockId::IronChestplate, 1, 1),
                    (BlockId::Glowstone, 2, 6),
                    (BlockId::CookedBeef, 3, 7),
                    (BlockId::Arrow, 6, 16),
                    (BlockId::BirchSapling, 2, 4),
                    (BlockId::SpruceSapling, 2, 4),
                ],
            ),
            ChestLootKind::RetherFortress => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::GoldIngot, 3, 9),
                    (BlockId::Diamond, 1, 3),
                    (BlockId::IronIngot, 3, 8),
                    (BlockId::Obsidian, 2, 6),
                    (BlockId::Glowstone, 3, 8),
                    (BlockId::RetherBricks, 6, 16),
                    (BlockId::GoldSword, 1, 1),
                    (BlockId::IronChestplate, 1, 1),
                    (BlockId::FlintAndSteel, 1, 1),
                    (BlockId::CoalOre, 4, 12),
                    (BlockId::Arrow, 6, 16),
                    (BlockId::CookedPorkchop, 2, 6),
                ],
            ),
            ChestLootKind::RetherCastle => generate_chest_loot(
                seed,
                pos,
                &[
                    (BlockId::Diamond, 2, 6),
                    (BlockId::Emerald, 3, 8),
                    (BlockId::GoldBlock, 1, 2),
                    (BlockId::GoldIngot, 4, 12),
                    (BlockId::Obsidian, 3, 8),
                    (BlockId::Glowstone, 4, 10),
                    (BlockId::DiamondSword, 1, 1),
                    (BlockId::DiamondHelmet, 1, 1),
                    (BlockId::BlackStone, 8, 20),
                    (BlockId::RetherBricks, 8, 20),
                    (BlockId::FlintAndSteel, 1, 1),
                    (BlockId::CookedBeef, 4, 9),
                ],
            ),
        }
    }

    /// Infers the most appropriate structure loot table from dimension, elevation, and nearby blocks.
    pub fn detect_loot_kind(pos: IVec3, in_rether: bool, surrounding: &[BlockId]) -> ChestLootKind {
        let has = |blk: BlockId| surrounding.contains(&blk);
        if in_rether {
            if has(BlockId::BlackStone)
                || has(BlockId::BlackCobblestone)
                || has(BlockId::DarkStone)
                || has(BlockId::GoldBlock)
            {
                return ChestLootKind::RetherCastle;
            }
            return ChestLootKind::RetherFortress;
        }
        if pos.y >= 74
            && (has(BlockId::Obsidian)
                || has(BlockId::EmeraldBlock)
                || (has(BlockId::Grass) && !has(BlockId::Snow)))
        {
            return ChestLootKind::FloatingIsland;
        }
        if pos.y <= 24
            && (has(BlockId::Water)
                || (surrounding.iter().any(|b| b.is_wool())
                    && (has(BlockId::Planks) || has(BlockId::SprucePlanks))))
        {
            return ChestLootKind::Shipwreck;
        }
        if has(BlockId::GoldBlock)
            || has(BlockId::IronBlock)
            || (has(BlockId::DarkStone) && (has(BlockId::SprucePlanks) || has(BlockId::Torch)))
            || (has(BlockId::Cobblestone) && has(BlockId::Bookshelf) && has(BlockId::Torch))
        {
            return ChestLootKind::Castle;
        }
        if has(BlockId::Furnace) || has(BlockId::FurnaceLit) || has(BlockId::StoneSlab) || has(BlockId::Lava) {
            return ChestLootKind::Blacksmith;
        }
        if has(BlockId::IronBars)
            || (pos.y <= 18
                && (has(BlockId::Stone)
                    || has(BlockId::DarkStone)
                    || has(BlockId::DarkCobblestone)
                    || has(BlockId::MossyCobblestone)))
        {
            return ChestLootKind::Dungeon;
        }
        if has(BlockId::MossyCobblestone)
            || has(BlockId::MossyCobblestoneStairs)
            || has(BlockId::Sandstone)
        {
            return ChestLootKind::Ruin;
        }
        ChestLootKind::House
    }

    /// Generates guaranteed contextual loot for any naturally generated chest.
    pub fn generate_for_context(
        seed: u32,
        pos: IVec3,
        in_rether: bool,
        surrounding: &[BlockId],
    ) -> Self {
        let kind = Self::detect_loot_kind(pos, in_rether, surrounding);
        Self::generate_for_kind(seed, pos, kind)
    }

    /// Adds an `ItemStack` to the chest preserving durability and `meta_id`, never stacking damageables.
    pub fn add_stack(&mut self, stack: ItemStack) -> u8 {
        if stack.block == BlockId::Air || stack.count == 0 {
            return 0;
        }
        let max_dur = stack.block.max_durability();
        if max_dur > 0 {
            let mut rem = stack.count;
            let dur = stack.durability.clamp(1, max_dur);
            for slot in &mut self.items {
                if slot.is_none() {
                    *slot = Some(ItemStack::with_meta(stack.block, 1, dur, stack.meta_id));
                    rem -= 1;
                    if rem == 0 {
                        return 0;
                    }
                }
            }
            return rem;
        }
        let mut count = stack.count;
        for slot in &mut self.items {
            if let Some(existing) = slot {
                if existing.block == stack.block
                    && existing.meta_id == stack.meta_id
                    && existing.count < 64
                {
                    let to_add = count.min(64 - existing.count);
                    existing.count += to_add;
                    count -= to_add;
                    if count == 0 {
                        return 0;
                    }
                }
            }
        }
        for slot in &mut self.items {
            if slot.is_none() {
                let to_add = count.min(64);
                *slot = Some(ItemStack::with_meta(stack.block, to_add, 0, stack.meta_id));
                count -= to_add;
                if count == 0 {
                    return 0;
                }
            }
        }
        count
    }

    /// Adds items to the chest, stacking where possible. Returns remaining unplaced count.
    pub fn add_item(&mut self, block: BlockId, mut count: u8) -> u8 {
        if block == BlockId::Air || count == 0 {
            return 0;
        }
        if block.max_durability() > 0 {
            return self.add_stack(ItemStack::new(block, count));
        }
        for slot in &mut self.items {
            if let Some(stack) = slot {
                if stack.block == block && stack.count < 64 {
                    let to_add = count.min(64 - stack.count);
                    stack.count += to_add;
                    count -= to_add;
                    if count == 0 {
                        return 0;
                    }
                }
            }
        }
        for slot in &mut self.items {
            if slot.is_none() {
                let to_add = count.min(64);
                *slot = Some(ItemStack::new(block, to_add));
                count -= to_add;
                if count == 0 {
                    return 0;
                }
            }
        }
        count
    }
}

/// Data stored for an individual furnace tile entity (smelting logic, fuel and cook progress).
#[derive(Clone, Debug, PartialEq)]
pub struct FurnaceData {
    pub input: Option<ItemStack>,
    pub fuel: Option<ItemStack>,
    pub output: Option<ItemStack>,
    pub burn_time_remaining: f32,
    pub burn_time_total: f32,
    pub cook_progress: f32,
}

impl FurnaceData {
    pub fn new() -> Self {
        Self {
            input: None,
            fuel: None,
            output: None,
            burn_time_remaining: 0.0,
            burn_time_total: 0.0,
            cook_progress: 0.0,
        }
    }

    pub fn is_burning(&self) -> bool {
        self.burn_time_remaining > 0.0
    }

    /// Ticks the furnace forward in time. Returns `true` if the burning state (lit/unlit) changed.
    pub fn tick(&mut self, dt: f32) -> bool {
        let was_burning = self.is_burning();

        let can_smelt = if let Some(input_stack) = self.input {
            if let Some(res) = smelting_result(input_stack.block) {
                match self.output {
                    None => true,
                    Some(out) if out.block == res && out.count < 64 => true,
                    _ => false,
                }
            } else {
                false
            }
        } else {
            false
        };

        // If not burning but we have smeltable items, attempt to consume fuel
        if self.burn_time_remaining <= 0.0 && can_smelt {
            if let Some(fuel_stack) = &mut self.fuel {
                if let Some(burn_dur) = fuel_burn_time(fuel_stack.block) {
                    self.burn_time_remaining = burn_dur;
                    self.burn_time_total = burn_dur;
                    fuel_stack.count -= 1;
                    if fuel_stack.count == 0 {
                        self.fuel = None;
                    }
                }
            }
        }

        // Advance or extinguish burning fuel
        if self.burn_time_remaining > 0.0 {
            self.burn_time_remaining = (self.burn_time_remaining - dt).max(0.0);
            if self.burn_time_remaining == 0.0 {
                self.burn_time_total = 0.0;
            }
        }

        // Advance cooking progress if actively burning and smelting is valid
        if self.burn_time_remaining > 0.0 && can_smelt {
            self.cook_progress += dt;
            if self.cook_progress >= SMELT_DURATION {
                self.cook_progress = 0.0;
                // Produce output item
                if let Some(input_stack) = &mut self.input {
                    if let Some(res) = smelting_result(input_stack.block) {
                        match &mut self.output {
                            None => {
                                self.output = Some(ItemStack::new(res, 1));
                            }
                            Some(out) => {
                                out.count += 1;
                            }
                        }
                        input_stack.count -= 1;
                        if input_stack.count == 0 {
                            self.input = None;
                        }
                    }
                }
            }
        } else if !can_smelt {
            self.cook_progress = 0.0;
        }

        let is_burning_now = self.is_burning();
        was_burning != is_burning_now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_furnace_smelting_food_and_ores() {
        let mut furnace = FurnaceData::new();
        furnace.input = Some(ItemStack::new(BlockId::RawPorkchop, 2));
        furnace.fuel = Some(ItemStack::new(BlockId::CoalOre, 1));

        // Tick to consume fuel and cook first porkchop (SMELT_DURATION = 10s)
        let state_changed = furnace.tick(5.0);
        assert!(state_changed); // lit
        assert!(furnace.is_burning());
        assert_eq!(furnace.fuel, None); // 1 coal consumed

        furnace.tick(5.0); // complete cooking
        assert_eq!(furnace.output, Some(ItemStack::new(BlockId::CookedPorkchop, 1)));
        assert_eq!(furnace.input, Some(ItemStack::new(BlockId::RawPorkchop, 1)));
        assert!(furnace.is_burning()); // Coal lasts 80s, so still burning

        furnace.tick(10.0); // cook second porkchop
        assert_eq!(furnace.output, Some(ItemStack::new(BlockId::CookedPorkchop, 2)));
        assert_eq!(furnace.input, None);

        // Fuel continues to burn down even when input is empty (nothing being smelted)
        assert!(furnace.is_burning());
        assert_eq!(furnace.burn_time_remaining, 60.0); // 80 - 5 - 5 - 10 = 60

        furnace.tick(30.0);
        assert!(furnace.is_burning());
        assert_eq!(furnace.burn_time_remaining, 30.0);

        let went_out = furnace.tick(30.0);
        assert!(went_out);
        assert!(!furnace.is_burning());
        assert_eq!(furnace.burn_time_remaining, 0.0);
    }

    #[test]
    fn test_smelting_recipes() {
        assert_eq!(smelting_result(BlockId::RawPorkchop), Some(BlockId::CookedPorkchop));
        assert_eq!(smelting_result(BlockId::RawBeef), Some(BlockId::CookedBeef));
        assert_eq!(smelting_result(BlockId::RawChicken), Some(BlockId::CookedChicken));
        assert_eq!(smelting_result(BlockId::RawCod), Some(BlockId::CookedCod));
        assert_eq!(smelting_result(BlockId::RawSalmon), Some(BlockId::CookedSalmon));
        assert_eq!(smelting_result(BlockId::Kelp), Some(BlockId::DriedKelp));
        assert_eq!(smelting_result(BlockId::Sand), Some(BlockId::Glass));
        assert_eq!(smelting_result(BlockId::IronOre), Some(BlockId::IronOunce));
        assert_eq!(smelting_result(BlockId::GoldOre), Some(BlockId::GoldOunce));
        assert_eq!(smelting_result(BlockId::Wood), Some(BlockId::CoalOre));
        assert_eq!(smelting_result(BlockId::Cobblestone), Some(BlockId::Stone));
        assert_eq!(smelting_result(BlockId::Stone), Some(BlockId::SmoothStone));
        assert_eq!(smelting_result(BlockId::ClayBall), Some(BlockId::Brick));
        assert_eq!(smelting_result(BlockId::Air), None);
    }

    #[test]
    fn test_chest_loot_generation_and_stacking() {
        let mut chest = ChestData::generate_house_loot(12345, IVec3::new(10, 64, 10));
        let occupied = chest.items.iter().filter(|s| s.is_some()).count();
        assert!(occupied >= 6);

        let rem = chest.add_item(BlockId::Torch, 10);
        assert_eq!(rem, 0); // Stacked or placed into free slot
    }

    #[test]
    fn chest_loot_varies_by_position_and_is_deterministic() {
        let pos_a = IVec3::new(10, 64, 10);
        let pos_b = IVec3::new(11, 64, 10);
        let house_a = ChestData::generate_house_loot(12345, pos_a);
        let house_b = ChestData::generate_house_loot(12345, pos_b);
        assert_eq!(house_a, ChestData::generate_house_loot(12345, pos_a));
        assert_ne!(house_a, house_b);

        let blacksmith_a = ChestData::generate_blacksmith_loot(12345, pos_a);
        let blacksmith_b = ChestData::generate_blacksmith_loot(12345, pos_b);
        assert_eq!(
            blacksmith_a,
            ChestData::generate_blacksmith_loot(12345, pos_a)
        );
        assert_ne!(blacksmith_a, blacksmith_b);
    }

    #[test]
    fn all_natural_chest_loot_kinds_are_guaranteed_non_empty() {
        let all_kinds = [
            ChestLootKind::House,
            ChestLootKind::Blacksmith,
            ChestLootKind::Shipwreck,
            ChestLootKind::Dungeon,
            ChestLootKind::Ruin,
            ChestLootKind::Castle,
            ChestLootKind::FloatingIsland,
            ChestLootKind::RetherFortress,
            ChestLootKind::RetherCastle,
        ];
        for (i, &kind) in all_kinds.iter().enumerate() {
            let chest = ChestData::generate_for_kind(42, IVec3::new(i as i32 * 13, 30, 7), kind);
            let occupied = chest.items.iter().filter(|s| s.is_some()).count();
            assert!(occupied >= 6, "loot kind {:?} must always contain items", kind);
        }
        assert_eq!(
            ChestData::detect_loot_kind(IVec3::new(0, 92, 0), false, &[BlockId::Obsidian, BlockId::Grass]),
            ChestLootKind::FloatingIsland
        );
        assert_eq!(
            ChestData::detect_loot_kind(IVec3::new(0, 35, 0), true, &[BlockId::BlackStone, BlockId::RetherBricks]),
            ChestLootKind::RetherCastle
        );
    }

    #[test]
    fn natural_chest_loot_tools_and_armor_are_worn_at_most_80_percent() {
        let all_kinds = [
            ChestLootKind::House,
            ChestLootKind::Blacksmith,
            ChestLootKind::Shipwreck,
            ChestLootKind::Dungeon,
            ChestLootKind::Ruin,
            ChestLootKind::Castle,
            ChestLootKind::FloatingIsland,
            ChestLootKind::RetherFortress,
            ChestLootKind::RetherCastle,
        ];
        let mut damageable_found = 0usize;
        for &kind in &all_kinds {
            for i in 0..24i32 {
                let chest = ChestData::generate_for_kind(
                    1337 + i as u32 * 17,
                    IVec3::new(i * 19, 32 + (i % 7), -i * 11),
                    kind,
                );
                for stack in chest.items.iter().flatten() {
                    let max_dur = stack.block.max_durability();
                    if max_dur > 0 {
                        damageable_found += 1;
                        let max_allowed = ((u32::from(max_dur) * 80) / 100).max(1) as u16;
                        assert!(
                            stack.durability >= 1 && stack.durability <= max_allowed,
                            "{:?} in {:?} chest spawned with durability {}/{} (max allowed {})",
                            stack.block,
                            kind,
                            stack.durability,
                            max_dur,
                            max_allowed
                        );
                        assert!(
                            stack.durability < max_dur,
                            "{:?} in {:?} chest must be visibly worn",
                            stack.block,
                            kind
                        );
                    }
                }
            }
        }
        assert!(
            damageable_found >= 40,
            "expected at least 40 tools/armor across loot tables, found {damageable_found}"
        );
    }

    #[test]
    fn test_fuel_burn_times() {
        assert_eq!(fuel_burn_time(BlockId::CoalOre), Some(80.0));
        assert_eq!(fuel_burn_time(BlockId::CoalBlock), Some(720.0));
        assert_eq!(fuel_burn_time(BlockId::Wood), Some(15.0));
        assert_eq!(fuel_burn_time(BlockId::Planks), Some(15.0));
        assert_eq!(fuel_burn_time(BlockId::Chest), Some(15.0));
        assert_eq!(fuel_burn_time(BlockId::Door), Some(10.0));
        assert_eq!(fuel_burn_time(BlockId::WoodenPickaxe), Some(10.0));
        assert_eq!(fuel_burn_time(BlockId::Stick), Some(5.0));
        assert_eq!(fuel_burn_time(BlockId::Leaves), Some(2.0));
        assert_eq!(fuel_burn_time(BlockId::Stone), None);
        assert_eq!(fuel_burn_time(BlockId::Dirt), None);
    }
}
