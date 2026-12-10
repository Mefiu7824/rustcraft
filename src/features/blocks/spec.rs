//! Compile-time physical, optical, and mining metadata table (`BlockSpec`, `VANILLA_SPECS`).
//! Centralizes block attributes (`is_solid`, `is_transparent`, `break_time`, etc.) outside giant `match` blocks.

use super::constants::{VANILLA_BLOCK_COUNT, WOOL_BREAK_TIME_SECS};
use super::id::BlockId;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MiningCategory {
    None,
    PickaxeTier0,
    PickaxeTier2,
    PickaxeObsidian,
    AxeTarget,
    ShovelTarget,
    HoeCropTarget,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BlockSpec {
    pub solid: bool,
    pub transparent: bool,
    pub placeable: bool,
    pub targetable: bool,
    pub leaves: bool,
    pub half_block: bool,
    pub stairs: bool,
    pub crop: bool,
    pub break_time: f32,
    pub required_pickaxe_tier: Option<u8>,
    pub mining_category: MiningCategory,
}

const DEFAULT_SPEC: BlockSpec = BlockSpec {
    solid: true,
    transparent: false,
    placeable: true,
    targetable: true,
    leaves: false,
    half_block: false,
    stairs: false,
    crop: false,
    break_time: 0.0,
    required_pickaxe_tier: None,
    mining_category: MiningCategory::None,
};

const fn set_non_solid(specs: &mut [BlockSpec; VANILLA_BLOCK_COUNT]) {
    use BlockId as B;
    let non_solid = [
        B::Air, B::Water, B::Lava, B::Stick,
        B::WoodenPickaxe, B::StonePickaxe, B::IronPickaxe,
        B::WoodenAxe, B::StoneAxe, B::IronAxe,
        B::WoodenShovel, B::StoneShovel, B::IronShovel,
        B::WoodenSword, B::StoneSword, B::IronSword,
        B::Torch, B::RawPorkchop, B::CookedPorkchop, B::RawBeef, B::CookedBeef, B::Apple, B::DoorOpen,
        B::IronIngot, B::GoldIngot, B::IronOunce, B::GoldOunce,
        B::RawChicken, B::CookedChicken, B::Feather, B::PigSpawnEgg, B::CowSpawnEgg, B::ChickenSpawnEgg,
        B::Diamond, B::DiamondPickaxe, B::DiamondAxe, B::DiamondShovel, B::DiamondSword,
        B::GoldPickaxe, B::GoldAxe, B::GoldShovel, B::GoldSword,
        B::Ladder, B::WoodenHoe, B::StoneHoe, B::IronHoe, B::DiamondHoe, B::GoldHoe,
        B::WheatSeeds, B::WheatCrop, B::Wheat, B::Bread, B::Carrot, B::CarrotCrop,
        B::Potato, B::PotatoCrop, B::BakedPotato, B::Sapling, B::BoneMeal,
        B::RustStone, B::RustStoneWireLit,
        B::Lever, B::LeverOn, B::Button, B::ButtonPressed, B::PressurePlate, B::PressurePlatePressed,
        B::SheepSpawnEgg, B::Shears, B::Kelp, B::Seagrass,
        B::RawCod, B::CookedCod, B::RawSalmon, B::CookedSalmon, B::Pufferfish, B::TropicalFish,
        B::DriedKelp, B::DolphinSpawnEgg, B::FishSpawnEgg, B::FishingRod,
        B::Emerald, B::VillagerSpawnEgg, B::IronGolemSpawnEgg, B::ClayBall, B::Brick, B::Flint,
        B::Leather, B::LeatherHelmet, B::LeatherChestplate, B::LeatherLeggings, B::LeatherBoots,
        B::IronHelmet, B::IronChestplate, B::IronLeggings, B::IronBoots,
        B::GoldHelmet, B::GoldChestplate, B::GoldLeggings, B::GoldBoots,
        B::DiamondHelmet, B::DiamondChestplate, B::DiamondLeggings, B::DiamondBoots,
        B::Bow, B::Arrow, B::Shield, B::StringItem, B::SpiderEye, B::SpiderSpawnEgg,
        B::RetherQuartz, B::FlintAndSteel,
        B::SpruceSapling, B::JungleSapling, B::BirchSapling, B::FallenGuardianSpawnEgg,
    ];
    let mut i = 0;
    while i < non_solid.len() {
        let idx = non_solid[i].to_u8() as usize;
        specs[idx].solid = false;
        specs[idx].targetable = false;
        i += 1;
    }
}

const fn set_transparent_and_flags(specs: &mut [BlockSpec; VANILLA_BLOCK_COUNT]) {
    use BlockId as B;
    let transparent = [
        B::Air, B::Leaves, B::Water, B::Lava, B::SnowLeaves, B::Door, B::Glass,
        B::CherryLeaves, B::AutumnLeaves, B::Torch, B::DoorOpen, B::Chest, B::Bed,
        B::WoodenSlab, B::StoneSlab, B::WoodenStairs, B::StoneStairs, B::Ladder,
        B::WheatCrop, B::CarrotCrop, B::PotatoCrop, B::Sapling,
        B::RustStone, B::RustStoneWireLit,
        B::Lever, B::LeverOn, B::Button, B::ButtonPressed, B::PressurePlate, B::PressurePlatePressed,
        B::Kelp, B::Seagrass, B::RawCod, B::CookedCod, B::RawSalmon, B::CookedSalmon,
        B::Pufferfish, B::TropicalFish, B::DriedKelp, B::DolphinSpawnEgg, B::FishSpawnEgg, B::FishingRod,
        B::ClayBall, B::Brick, B::Flint, B::BrickStairs, B::BrickSlab,
        B::CobblestoneStairs, B::CobblestoneSlab, B::SandstoneStairs, B::SandstoneSlab,
        B::Leather, B::LeatherHelmet, B::LeatherChestplate, B::LeatherLeggings, B::LeatherBoots,
        B::IronHelmet, B::IronChestplate, B::IronLeggings, B::IronBoots,
        B::GoldHelmet, B::GoldChestplate, B::GoldLeggings, B::GoldBoots,
        B::DiamondHelmet, B::DiamondChestplate, B::DiamondLeggings, B::DiamondBoots,
        B::Bow, B::Arrow, B::Shield, B::RetherQuartz, B::FlintAndSteel,
        B::DarkStoneStairs, B::DarkStoneSlab, B::DarkCobblestoneStairs, B::DarkCobblestoneSlab,
        B::BlackStoneStairs, B::BlackStoneSlab, B::BlackCobblestoneStairs, B::BlackCobblestoneSlab,
        B::MossyCobblestoneStairs, B::MossyCobblestoneSlab,
        B::SpruceLeaves, B::SpruceSapling, B::SpruceStairs, B::SpruceSlab,
        B::JungleLeaves, B::JungleSapling, B::JungleStairs, B::JungleSlab,
        B::BirchLeaves, B::BirchSapling, B::BirchStairs, B::BirchSlab,
        B::IronBars,
    ];
    let mut i = 0;
    while i < transparent.len() {
        specs[transparent[i].to_u8() as usize].transparent = true;
        i += 1;
    }

    let extra_targetable = [
        B::DoorOpen, B::Torch, B::Ladder, B::WheatCrop, B::CarrotCrop, B::PotatoCrop, B::Sapling,
        B::SpruceSapling, B::JungleSapling, B::BirchSapling,
        B::RustStone, B::RustStoneWireLit,
        B::Lever, B::LeverOn, B::Button, B::ButtonPressed, B::PressurePlate, B::PressurePlatePressed,
        B::Kelp, B::Seagrass,
    ];
    i = 0;
    while i < extra_targetable.len() {
        specs[extra_targetable[i].to_u8() as usize].targetable = true;
        i += 1;
    }

    let non_placeable = [
        B::Air, B::DoorOpen, B::Stick,
        B::WoodenPickaxe, B::StonePickaxe, B::IronPickaxe,
        B::WoodenAxe, B::StoneAxe, B::IronAxe,
        B::WoodenShovel, B::StoneShovel, B::IronShovel,
        B::WoodenSword, B::StoneSword, B::IronSword,
        B::WoodenHoe, B::StoneHoe, B::IronHoe, B::DiamondHoe, B::GoldHoe,
        B::RawPorkchop, B::CookedPorkchop, B::RawBeef, B::CookedBeef, B::Apple,
        B::IronIngot, B::GoldIngot, B::IronOunce, B::GoldOunce,
        B::RawChicken, B::CookedChicken, B::Feather, B::PigSpawnEgg, B::CowSpawnEgg, B::ChickenSpawnEgg,
        B::Diamond, B::DiamondPickaxe, B::DiamondAxe, B::DiamondShovel, B::DiamondSword,
        B::GoldPickaxe, B::GoldAxe, B::GoldShovel, B::GoldSword,
        B::Bone, B::Gunpowder, B::WheatSeeds, B::Wheat, B::Bread, B::Carrot, B::Potato, B::BakedPotato, B::BoneMeal,
        B::RustStoneWireLit, B::RustStoneLampLit, B::LeverOn, B::ButtonPressed, B::PressurePlatePressed,
        B::Shears, B::SheepSpawnEgg,
        B::RawCod, B::CookedCod, B::RawSalmon, B::CookedSalmon, B::Pufferfish, B::TropicalFish,
        B::DriedKelp, B::DolphinSpawnEgg, B::FishSpawnEgg, B::FishingRod,
        B::Emerald, B::VillagerSpawnEgg, B::IronGolemSpawnEgg, B::ClayBall, B::Brick, B::Flint,
        B::Leather, B::LeatherHelmet, B::LeatherChestplate, B::LeatherLeggings, B::LeatherBoots,
        B::IronHelmet, B::IronChestplate, B::IronLeggings, B::IronBoots,
        B::GoldHelmet, B::GoldChestplate, B::GoldLeggings, B::GoldBoots,
        B::DiamondHelmet, B::DiamondChestplate, B::DiamondLeggings, B::DiamondBoots,
        B::Bow, B::Arrow, B::Shield, B::StringItem, B::SpiderEye, B::SpiderSpawnEgg,
        B::RetherQuartz, B::FlintAndSteel, B::FallenGuardianSpawnEgg,
    ];
    i = 0;
    while i < non_placeable.len() {
        specs[non_placeable[i].to_u8() as usize].placeable = false;
        i += 1;
    }

    let mut k = 0;
    let leaves = [
        B::Leaves, B::SnowLeaves, B::CherryLeaves, B::AutumnLeaves,
        B::SpruceLeaves, B::JungleLeaves, B::BirchLeaves,
    ];
    while k < leaves.len() { specs[leaves[k].to_u8() as usize].leaves = true; k += 1; }

    k = 0;
    let slabs = [
        B::WoodenSlab, B::StoneSlab, B::BrickSlab, B::CobblestoneSlab, B::SandstoneSlab, B::Bed,
        B::DarkStoneSlab, B::DarkCobblestoneSlab, B::BlackStoneSlab, B::BlackCobblestoneSlab,
        B::MossyCobblestoneSlab, B::SpruceSlab, B::JungleSlab, B::BirchSlab,
    ];
    while k < slabs.len() { specs[slabs[k].to_u8() as usize].half_block = true; k += 1; }

    k = 0;
    let stairs = [
        B::WoodenStairs, B::StoneStairs, B::BrickStairs, B::CobblestoneStairs, B::SandstoneStairs,
        B::DarkStoneStairs, B::DarkCobblestoneStairs, B::BlackStoneStairs, B::BlackCobblestoneStairs,
        B::MossyCobblestoneStairs, B::SpruceStairs, B::JungleStairs, B::BirchStairs,
    ];
    while k < stairs.len() { specs[stairs[k].to_u8() as usize].stairs = true; k += 1; }

    k = 0;
    let crops = [B::WheatCrop, B::CarrotCrop, B::PotatoCrop];
    while k < crops.len() { specs[crops[k].to_u8() as usize].crop = true; k += 1; }
}

const fn set_break_and_mining(specs: &mut [BlockSpec; VANILLA_BLOCK_COUNT]) {
    use BlockId as B;
    use MiningCategory as M;

    macro_rules! assign_field {
        ($field:ident = $val:expr; [$($b:expr),* $(,)?]) => {{
            let arr = [$($b),*];
            let mut idx = 0;
            while idx < arr.len() {
                specs[arr[idx].to_u8() as usize].$field = $val;
                idx += 1;
            }
        }};
    }

    let mut w = B::WhiteWool.to_u8() as usize;
    while w <= B::BlackWool.to_u8() as usize {
        specs[w].break_time = WOOL_BREAK_TIME_SECS;
        w += 1;
    }

    let break_times: [(BlockId, f32); 72] = [
        (B::Grass, 0.6), (B::Dirt, 0.5), (B::Stone, 1.5), (B::Sand, 0.5), (B::Wood, 2.0),
        (B::Leaves, 0.2), (B::CherryLeaves, 0.2), (B::AutumnLeaves, 0.2), (B::Snow, 0.2), (B::Cactus, 0.4),
        (B::CoalOre, 1.5), (B::IronOre, 1.5), (B::GoldOre, 3.0), (B::DiamondOre, 3.0), (B::EmeraldOre, 3.0),
        (B::IronBlock, 5.0), (B::GoldBlock, 3.0), (B::DiamondBlock, 5.0), (B::EmeraldBlock, 5.0), (B::CoalBlock, 5.0),
        (B::Bedrock, f32::INFINITY), (B::SnowLeaves, 0.2), (B::Planks, 1.5), (B::CraftingTable, 1.5), (B::Chest, 2.0),
        (B::Furnace, 3.5), (B::FurnaceLit, 3.5), (B::Door, 1.5), (B::DoorOpen, 1.5), (B::Glass, 0.3), (B::Ice, 0.5),
        (B::Mud, 0.6), (B::Bed, 0.4), (B::WoodenSlab, 1.0), (B::StoneSlab, 1.0), (B::WoodenStairs, 1.2), (B::StoneStairs, 1.2),
        (B::Ladder, 0.4), (B::Farmland, 0.6), (B::FarmlandWet, 0.6),
        (B::WheatCrop, 0.05), (B::CarrotCrop, 0.05), (B::PotatoCrop, 0.05), (B::Sapling, 0.05),
        (B::Kelp, 0.05), (B::Seagrass, 0.05), (B::RustStoneOre, 3.0), (B::RustStoneBlock, 5.0),
        (B::RustStoneLamp, 0.3), (B::RustStoneLampLit, 0.3), (B::RustStone, 0.05), (B::RustStoneWireLit, 0.05),
        (B::Lever, 0.5), (B::LeverOn, 0.5), (B::Button, 0.5), (B::ButtonPressed, 0.5),
        (B::PressurePlate, 0.5), (B::PressurePlatePressed, 0.5), (B::Clay, 0.6), (B::Gravel, 0.6),
        (B::Cobblestone, 2.0), (B::MossyCobblestone, 2.0), (B::CobblestoneStairs, 2.0), (B::CobblestoneSlab, 2.0),
        (B::Bricks, 2.0), (B::BrickStairs, 2.0), (B::BrickSlab, 2.0),
        (B::Retherrack, 0.4), (B::RetherBricks, 2.0), (B::Glowstone, 0.4), (B::SoulSand, 0.5), (B::RetherQuartzOre, 2.2),
    ];
    let mut i = 0;
    while i < break_times.len() {
        specs[break_times[i].0.to_u8() as usize].break_time = break_times[i].1;
        i += 1;
    }
    assign_field!(break_time = 0.8; [B::Sandstone, B::SandstoneStairs, B::SandstoneSlab]);
    assign_field!(break_time = 1.8; [B::DarkStone, B::DarkStoneStairs, B::DarkStoneSlab]);
    assign_field!(break_time = 2.2; [
        B::DarkCobblestone, B::DarkCobblestoneStairs, B::DarkCobblestoneSlab,
        B::BlackStone, B::BlackStoneStairs, B::BlackStoneSlab,
        B::BlackCobblestone, B::BlackCobblestoneStairs, B::BlackCobblestoneSlab,
        B::MossyCobblestoneStairs, B::MossyCobblestoneSlab,
    ]);
    assign_field!(break_time = 2.0; [B::SpruceWood, B::JungleWood, B::BirchWood]);
    assign_field!(break_time = 1.5; [B::SprucePlanks, B::JunglePlanks, B::BirchPlanks]);
    assign_field!(break_time = 1.2; [B::SpruceStairs, B::JungleStairs, B::BirchStairs]);
    assign_field!(break_time = 1.0; [B::SpruceSlab, B::JungleSlab, B::BirchSlab]);
    assign_field!(break_time = 0.2; [B::SpruceLeaves, B::JungleLeaves, B::BirchLeaves]);
    assign_field!(break_time = 0.05; [B::SpruceSapling, B::JungleSapling, B::BirchSapling]);
    specs[B::SmoothStone.to_u8() as usize].break_time = 2.0;
    specs[B::Obsidian.to_u8() as usize].break_time = 50.0;
    specs[B::Bookshelf.to_u8() as usize].break_time = 1.5;
    specs[B::IronBars.to_u8() as usize].break_time = 5.0;

    assign_field!(required_pickaxe_tier = Some(0); [
        B::Stone, B::Cobblestone, B::CoalOre, B::RetherQuartzOre, B::IronBars,
        B::DarkStone, B::DarkCobblestone, B::DarkStoneStairs, B::DarkStoneSlab,
        B::DarkCobblestoneStairs, B::DarkCobblestoneSlab,
        B::BlackStone, B::BlackCobblestone, B::BlackStoneStairs, B::BlackStoneSlab,
        B::BlackCobblestoneStairs, B::BlackCobblestoneSlab,
        B::MossyCobblestoneStairs, B::MossyCobblestoneSlab,
    ]);
    specs[B::IronOre.to_u8() as usize].required_pickaxe_tier = Some(1);
    assign_field!(required_pickaxe_tier = Some(2); [B::GoldOre, B::DiamondOre, B::EmeraldOre, B::RustStoneOre]);
    specs[B::Obsidian.to_u8() as usize].required_pickaxe_tier = Some(3);

    assign_field!(mining_category = M::PickaxeTier0; [
        B::Stone, B::CoalOre, B::IronOre, B::Ice, B::Furnace, B::FurnaceLit, B::IronBlock, B::GoldBlock, B::GoldOre,
        B::IronBars,
        B::CoalBlock, B::StoneSlab, B::StoneStairs, B::RustStoneOre, B::RustStoneBlock, B::RustStoneLamp, B::RustStoneLampLit,
        B::Cobblestone, B::MossyCobblestone, B::CobblestoneStairs, B::CobblestoneSlab, B::Bricks, B::BrickStairs, B::BrickSlab,
        B::Sandstone, B::SandstoneStairs, B::SandstoneSlab, B::SmoothStone,
        B::Retherrack, B::RetherBricks, B::RetherQuartzOre,
        B::DarkStone, B::DarkCobblestone, B::DarkStoneStairs, B::DarkStoneSlab,
        B::DarkCobblestoneStairs, B::DarkCobblestoneSlab,
        B::BlackStone, B::BlackCobblestone, B::BlackStoneStairs, B::BlackStoneSlab,
        B::BlackCobblestoneStairs, B::BlackCobblestoneSlab,
        B::MossyCobblestoneStairs, B::MossyCobblestoneSlab,
    ]);
    assign_field!(mining_category = M::PickaxeTier2; [B::DiamondOre, B::DiamondBlock, B::EmeraldOre, B::EmeraldBlock]);
    specs[B::Obsidian.to_u8() as usize].mining_category = M::PickaxeObsidian;
    assign_field!(mining_category = M::AxeTarget; [
        B::Wood, B::Planks, B::CraftingTable, B::Door, B::Cactus, B::Chest, B::WoodenSlab, B::WoodenStairs, B::Bed, B::Ladder, B::Bookshelf,
        B::SpruceWood, B::SprucePlanks, B::SpruceStairs, B::SpruceSlab,
        B::JungleWood, B::JunglePlanks, B::JungleStairs, B::JungleSlab,
        B::BirchWood, B::BirchPlanks, B::BirchStairs, B::BirchSlab,
    ]);
    assign_field!(mining_category = M::ShovelTarget; [B::Dirt, B::Grass, B::Sand, B::Snow, B::Mud, B::Farmland, B::FarmlandWet, B::Clay, B::Gravel, B::SoulSand]);
    assign_field!(mining_category = M::HoeCropTarget; [B::WheatCrop, B::CarrotCrop, B::PotatoCrop, B::Sapling, B::SpruceSapling, B::JungleSapling, B::BirchSapling]);
}

const fn build_vanilla_specs() -> [BlockSpec; VANILLA_BLOCK_COUNT] {
    let mut specs = [DEFAULT_SPEC; VANILLA_BLOCK_COUNT];
    set_non_solid(&mut specs);
    set_transparent_and_flags(&mut specs);
    set_break_and_mining(&mut specs);
    specs
}

pub const VANILLA_SPECS: [BlockSpec; VANILLA_BLOCK_COUNT] = build_vanilla_specs();

impl BlockId {
    #[inline(always)]
    pub const fn spec(self) -> &'static BlockSpec {
        let id = self.to_u8() as usize;
        if id < VANILLA_BLOCK_COUNT {
            &VANILLA_SPECS[id]
        } else {
            &DEFAULT_SPEC
        }
    }

    pub fn pick_item(self) -> Option<BlockId> {
        if matches!(self, BlockId::Air | BlockId::Water | BlockId::Lava) {
            return None;
        }
        let item = match self {
            BlockId::RustStoneWireLit => BlockId::RustStone,
            BlockId::RustStoneLampLit => BlockId::RustStoneLamp,
            BlockId::LeverOn => BlockId::Lever,
            BlockId::ButtonPressed => BlockId::Button,
            BlockId::PressurePlatePressed => BlockId::PressurePlate,
            BlockId::DoorOpen => BlockId::Door,
            BlockId::FurnaceLit => BlockId::Furnace,
            BlockId::Farmland | BlockId::FarmlandWet => BlockId::Dirt,
            BlockId::WheatCrop => BlockId::WheatSeeds,
            BlockId::CarrotCrop => BlockId::Carrot,
            BlockId::PotatoCrop => BlockId::Potato,
            other => other,
        };
        Some(item)
    }

    pub fn is_placeable(self) -> bool {
        match self {
            BlockId::Custom(id) => !crate::engine::modding::is_custom_item_only(id),
            _ => self.spec().placeable,
        }
    }

    #[inline(always)]
    pub fn is_leaves(self) -> bool { self.spec().leaves }

    #[inline(always)]
    pub fn is_wood(self) -> bool {
        matches!(self, BlockId::Wood | BlockId::SpruceWood | BlockId::JungleWood | BlockId::BirchWood)
    }

    #[inline(always)]
    pub fn is_planks(self) -> bool {
        matches!(self, BlockId::Planks | BlockId::SprucePlanks | BlockId::JunglePlanks | BlockId::BirchPlanks)
    }

    #[inline(always)]
    pub fn is_sapling(self) -> bool {
        matches!(self, BlockId::Sapling | BlockId::SpruceSapling | BlockId::JungleSapling | BlockId::BirchSapling)
    }

    #[inline(always)]
    pub fn is_half_block(self) -> bool { self.spec().half_block }

    #[inline(always)]
    pub fn is_stairs(self) -> bool { self.spec().stairs }

    #[inline(always)]
    pub fn is_ladder(self) -> bool { matches!(self, BlockId::Ladder) }

    #[inline(always)]
    pub fn is_crop(self) -> bool { self.spec().crop }

    #[inline(always)]
    pub fn has_block_meta(self) -> bool {
        matches!(self, BlockId::Water | BlockId::Lava | BlockId::Bed)
            || self.is_crop()
            || self.is_stairs()
    }

    #[inline(always)]
    pub fn is_bedrock(self) -> bool { matches!(self, BlockId::Bedrock) }

    #[inline(always)]
    pub fn is_solid(self) -> bool {
        match self {
            BlockId::Custom(id) => crate::engine::modding::is_custom_solid(id),
            _ => self.spec().solid,
        }
    }

    #[inline(always)]
    pub fn is_targetable(self) -> bool {
        match self {
            BlockId::Custom(id) => crate::engine::modding::is_custom_solid(id),
            _ => self.spec().targetable,
        }
    }

    #[inline(always)]
    pub fn is_transparent(self) -> bool {
        match self {
            BlockId::Custom(id) => crate::engine::modding::is_custom_transparent(id),
            _ => self.spec().transparent,
        }
    }

    #[inline(always)]
    pub fn is_opaque(self) -> bool {
        self.is_solid() && !self.is_transparent()
    }

    #[inline(always)]
    pub fn is_leaf(self) -> bool { self.spec().leaves }

    /// Break time in seconds (like Minecraft hardness). Creative breaks instantly.
    pub fn break_time(self) -> f32 {
        match self {
            BlockId::Custom(_) => 0.0,
            _ => self.spec().break_time,
        }
    }

    /// Blocks immune to TNT and Reaper (creeper) explosions.
    #[inline(always)]
    pub const fn is_blast_resistant(self) -> bool {
        matches!(self, BlockId::Bedrock | BlockId::Obsidian)
    }

    pub fn spawn_mob_kind(self) -> Option<crate::gameplay::mob::MobKind> {
        use crate::gameplay::mob::MobKind;
        match self {
            BlockId::PigSpawnEgg => Some(MobKind::Pig),
            BlockId::CowSpawnEgg => Some(MobKind::Cow),
            BlockId::ChickenSpawnEgg => Some(MobKind::Chicken),
            BlockId::SheepSpawnEgg => Some(MobKind::Sheep),
            BlockId::DolphinSpawnEgg => Some(MobKind::Dolphin),
            BlockId::FishSpawnEgg => Some(MobKind::Cod),
            BlockId::VillagerSpawnEgg => Some(MobKind::Villager),
            BlockId::IronGolemSpawnEgg => Some(MobKind::IronGolem),
            BlockId::SpiderSpawnEgg => Some(MobKind::Spider),
            BlockId::FallenGuardianSpawnEgg => Some(MobKind::FallenGuardian),
            _ => None,
        }
    }
}

/// Stair orientation metadata values stored in the low 2 bits of `Chunk::fluid_meta`.
/// `0` = ascends toward North (`-Z`, upper step on `z..z+0.5`, matches legacy default).
pub const STAIR_FACING_NORTH: u8 = 0;
/// `1` = ascends toward South (`+Z`, upper step on `z+0.5..z+1.0`).
pub const STAIR_FACING_SOUTH: u8 = 1;
/// `2` = ascends toward West (`-X`, upper step on `x..x+0.5`).
pub const STAIR_FACING_WEST: u8 = 2;
/// `3` = ascends toward East (`+X`, upper step on `x+0.5..x+1.0`).
pub const STAIR_FACING_EAST: u8 = 3;

/// Computes the stair ascending direction (`0..=3`) from a player/camera yaw angle in radians.
/// Uses the same horizontal forward convention as `Camera::forward_flat`: `(yaw.cos(), yaw.sin())`.
#[inline]
pub fn stair_facing_from_yaw(yaw: f32) -> u8 {
    let fx = yaw.cos();
    let fz = yaw.sin();
    if fx.abs() > fz.abs() {
        if fx >= 0.0 {
            STAIR_FACING_EAST
        } else {
            STAIR_FACING_WEST
        }
    } else if fz > 0.0 {
        STAIR_FACING_SOUTH
    } else {
        STAIR_FACING_NORTH
    }
}

/// Bed orientation metadata stored in `Chunk::fluid_meta`:
/// - bits `0..2`: facing from foot toward head (`STAIR_FACING_NORTH..=STAIR_FACING_EAST`)
/// - bit `2` (`BED_META_HEAD`): `1` = head half, `0` = foot half
/// - bit `3` (`BED_META_VALID`): `1` = explicit metadata present (`0` triggers neighbor auto-detect for legacy/village beds)
pub const BED_META_HEAD: u8 = 0x04;
pub const BED_META_VALID: u8 = 0x08;

/// Encodes bed facing (`0..=3`, foot -> head) and half (`is_head`) into block metadata.
#[inline]
pub fn bed_meta(facing: u8, is_head: bool) -> u8 {
    (facing & 0x03) | if is_head { BED_META_HEAD } else { 0 } | BED_META_VALID
}

/// Returns the `(dx, dz)` unit step from the foot half to the head half for a bed facing.
#[inline]
pub fn bed_facing_offset(facing: u8) -> (i32, i32) {
    match facing & 0x03 {
        STAIR_FACING_SOUTH => (0, 1),
        STAIR_FACING_WEST => (-1, 0),
        STAIR_FACING_EAST => (1, 0),
        _ => (0, -1),
    }
}

/// Converts a cardinal `(dx, dz)` offset (foot -> head) into a bed facing (`0..=3`).
#[inline]
pub fn bed_facing_from_offset(dx: i32, dz: i32) -> u8 {
    if dx > 0 {
        STAIR_FACING_EAST
    } else if dx < 0 {
        STAIR_FACING_WEST
    } else if dz > 0 {
        STAIR_FACING_SOUTH
    } else {
        STAIR_FACING_NORTH
    }
}

/// Decodes explicit bed metadata into `Some((facing, is_head))`, or `None` for legacy `meta == 0` beds.
#[inline]
pub fn decode_bed_meta(meta: u8) -> Option<(u8, bool)> {
    if (meta & BED_META_VALID) != 0 {
        Some((meta & 0x03, (meta & BED_META_HEAD) != 0))
    } else {
        None
    }
}

/// Returns the `(dx, dz)` step from this bed half to its paired partner given `(facing, is_head)`.
#[inline]
pub fn bed_mate_offset(facing: u8, is_head: bool) -> (i32, i32) {
    let (dx, dz) = bed_facing_offset(facing);
    if is_head {
        (-dx, -dz)
    } else {
        (dx, dz)
    }
}

/// Door leaf thickness (`3/16` of a block), shared between meshing, physics AABB, and raycasting.
pub const DOOR_THICKNESS: f32 = 0.1875;

/// Computes the world-space thin AABB `(min, max)` for a door half (`BlockId::Door` or `DoorOpen`).
/// Preserves neighbor-wall alignment, vertical pairing for upper halves, and double-door hinge mirroring.
pub fn door_aabb(
    wx: i32,
    wy: i32,
    wz: i32,
    is_open: bool,
    get_block: impl Fn(i32, i32, i32) -> BlockId,
) -> (crate::core::math::Vec3, crate::core::math::Vec3) {
    let below = get_block(wx, wy - 1, wz);
    let base_wy = if matches!(below, BlockId::Door | BlockId::DoorOpen) {
        wy - 1
    } else {
        wy
    };
    let is_door_nb = |dx: i32, dz: i32| {
        matches!(
            get_block(wx + dx, base_wy, wz + dz),
            BlockId::Door | BlockId::DoorOpen
        )
    };
    let is_wall_nb = |dx: i32, dz: i32| {
        let b = get_block(wx + dx, base_wy, wz + dz);
        b.is_solid() || matches!(b, BlockId::Door | BlockId::DoorOpen)
    };
    let ns_wall = is_wall_nb(0, -1) || is_wall_nb(0, 1);
    let ew_wall = is_wall_nb(-1, 0) || is_wall_nb(1, 0);
    let wall_along_z = ns_wall && !ew_wall;
    let span_z = is_open ^ wall_along_z;

    // DLACZEGO: W podwójnych drzwiach drugie skrzydło powinno mieć zawias po przeciwnej stronie,
    // aby po otwarciu oba skrzydła przylegały do framug zamiast stawać na środku przejścia.
    let mirror_hinge = if !wall_along_z {
        is_door_nb(-1, 0) && !is_door_nb(1, 0)
    } else {
        is_door_nb(0, -1) && !is_door_nb(0, 1)
    };

    let x = wx as f32;
    let y = wy as f32;
    let z = wz as f32;
    let (x0, x1, z0, z1) = if !span_z {
        if mirror_hinge && is_open {
            (x, x + 1.0, z + 1.0 - DOOR_THICKNESS, z + 1.0)
        } else {
            (x, x + 1.0, z, z + DOOR_THICKNESS)
        }
    } else if mirror_hinge && is_open {
        (x + 1.0 - DOOR_THICKNESS, x + 1.0, z, z + 1.0)
    } else {
        (x, x + DOOR_THICKNESS, z, z + 1.0)
    };

    (
        crate::core::math::Vec3::new(x0, y, z0),
        crate::core::math::Vec3::new(x1, y + 1.0, z1),
    )
}

/// Returns true iff two bed halves with explicit metadata point directly at each other as foot+head.
#[inline]
pub fn bed_halves_are_paired(meta_a: u8, offset_a_to_b: (i32, i32), meta_b: u8) -> bool {
    let (Some((fa, ha)), Some((fb, hb))) = (decode_bed_meta(meta_a), decode_bed_meta(meta_b))
    else {
        return false;
    };
    fa == fb && ha != hb && bed_mate_offset(fa, ha) == offset_a_to_b
}

/// Returns whether a neighbor block connects to an adjacent `BlockId::IronBars` pane.
#[inline]
pub fn iron_bars_connects_to(neighbor: BlockId) -> bool {
    matches!(neighbor, BlockId::IronBars | BlockId::Glass) || neighbor.is_opaque()
}

/// Returns `(north, south, west, east)` connection flags for `BlockId::IronBars` at `(wx, wy, wz)`.
#[inline]
pub fn iron_bars_connections(
    wx: i32,
    wy: i32,
    wz: i32,
    get_block: impl Fn(i32, i32, i32) -> BlockId,
) -> (bool, bool, bool, bool) {
    (
        iron_bars_connects_to(get_block(wx, wy, wz - 1)),
        iron_bars_connects_to(get_block(wx, wy, wz + 1)),
        iron_bars_connects_to(get_block(wx - 1, wy, wz)),
        iron_bars_connects_to(get_block(wx + 1, wy, wz)),
    )
}

/// Computes the world-space thin AABB `(min, max)` for `BlockId::IronBars`, shared across physics & raycasting.
pub fn iron_bars_aabb(
    wx: i32,
    wy: i32,
    wz: i32,
    get_block: impl Fn(i32, i32, i32) -> BlockId,
) -> (crate::core::math::Vec3, crate::core::math::Vec3) {
    let (north, south, west, east) = iron_bars_connections(wx, wy, wz, get_block);
    let x = wx as f32;
    let y = wy as f32;
    let z = wz as f32;
    let x0 = if west { x } else { x + 0.375 };
    let x1 = if east { x + 1.0 } else { x + 0.625 };
    let z0 = if north { z } else { z + 0.375 };
    let z1 = if south { z + 1.0 } else { z + 0.625 };
    (
        crate::core::math::Vec3::new(x0, y, z0),
        crate::core::math::Vec3::new(x1, y + 1.0, z1),
    )
}
