//! Default recipes for wool, beds, architectural slabs/stairs, doors, TNT, and RustStone circuits.

use crate::features::blocks::BlockId;

use super::types::{Recipe, RecipeBook};

pub(super) fn register_building_and_mechanic_recipes(book: &mut RecipeBook) {
    // Shears
    book.add(recipe!(2, 2, [_, IronIngot, IronIngot, _] => Shears * 1));
    book.add(recipe!(2, 2, [IronIngot, _, _, IronIngot] => Shears * 1));

    // Fishing rod
    book.add(recipe!(3, 3, [_, _, Stick, _, Stick, StringItem, Stick, _, StringItem] => FishingRod * 1));
    book.add(recipe!(2, 2, [Stick, StringItem, Stick, StringItem] => FishingRod * 1));
    book.add(recipe!(3, 3, [_, _, Stick, _, Stick, Feather, Stick, _, Feather] => FishingRod * 1));
    book.add(recipe!(3, 3, [_, _, Stick, _, Stick, WhiteWool, Stick, _, WhiteWool] => FishingRod * 1));
    book.add(recipe!(2, 2, [Stick, Feather, Stick, Feather] => FishingRod * 1));
    book.add(recipe!(2, 2, [Stick, WhiteWool, Stick, WhiteWool] => FishingRod * 1));

    // Wool & beds
    book.add(recipe!(2, 2, [StringItem, StringItem, StringItem, StringItem] => WhiteWool * 1));
    for &wool in &BlockId::WOOL_BLOCKS {
        book.add(Recipe::new(
            3, 2,
            vec![
                Some(wool), Some(wool), Some(wool),
                Some(BlockId::Planks), Some(BlockId::Planks), Some(BlockId::Planks),
            ],
            BlockId::Bed, 1,
        ));
    }
    book.add(recipe!(3, 2, [Feather, Feather, Feather, Planks, Planks, Planks] => Bed * 1));
    book.add(recipe!(3, 2, [Leaves, Leaves, Leaves, Planks, Planks, Planks] => Bed * 1));
    book.add(recipe!(2, 2, [Feather, Feather, Feather, Feather] => WhiteWool * 1));

    // Wool dyeing
    book.add(recipe!(1, 2, [Apple, WhiteWool] => RedWool * 1));
    book.add(recipe!(2, 1, [Apple, WhiteWool] => RedWool * 1));
    book.add(recipe!(1, 2, [Leaves, WhiteWool] => GreenWool * 1));
    book.add(recipe!(2, 1, [Leaves, WhiteWool] => GreenWool * 1));
    book.add(recipe!(1, 2, [Sapling, WhiteWool] => LimeWool * 1));
    book.add(recipe!(2, 1, [Sapling, WhiteWool] => LimeWool * 1));
    book.add(recipe!(1, 2, [CoalOre, WhiteWool] => BlackWool * 1));
    book.add(recipe!(2, 1, [CoalOre, WhiteWool] => BlackWool * 1));
    book.add(recipe!(1, 2, [Gunpowder, WhiteWool] => GrayWool * 1));
    book.add(recipe!(2, 1, [Gunpowder, WhiteWool] => GrayWool * 1));
    book.add(recipe!(1, 2, [BoneMeal, GrayWool] => LightGrayWool * 1));
    book.add(recipe!(2, 1, [BoneMeal, GrayWool] => LightGrayWool * 1));
    book.add(recipe!(1, 2, [Carrot, WhiteWool] => OrangeWool * 1));
    book.add(recipe!(2, 1, [Carrot, WhiteWool] => OrangeWool * 1));
    book.add(recipe!(1, 2, [Wheat, WhiteWool] => YellowWool * 1));
    book.add(recipe!(2, 1, [Wheat, WhiteWool] => YellowWool * 1));
    book.add(recipe!(1, 2, [BoneMeal, RedWool] => PinkWool * 1));
    book.add(recipe!(2, 1, [BoneMeal, RedWool] => PinkWool * 1));
    book.add(recipe!(1, 2, [Diamond, WhiteWool] => LightBlueWool * 1));
    book.add(recipe!(2, 1, [Diamond, WhiteWool] => LightBlueWool * 1));
    book.add(recipe!(1, 2, [Water, BlueWool] => CyanWool * 1));
    book.add(recipe!(2, 1, [Water, BlueWool] => CyanWool * 1));
    book.add(recipe!(1, 2, [RedWool, BlueWool] => PurpleWool * 1));
    book.add(recipe!(2, 1, [RedWool, BlueWool] => PurpleWool * 1));
    book.add(recipe!(1, 2, [Dirt, WhiteWool] => BrownWool * 1));
    book.add(recipe!(2, 1, [Dirt, WhiteWool] => BrownWool * 1));

    // Slabs & stairs
    for (mat, slab, stairs) in [
        (BlockId::Planks, BlockId::WoodenSlab, BlockId::WoodenStairs),
        (BlockId::SprucePlanks, BlockId::SpruceSlab, BlockId::SpruceStairs),
        (BlockId::JunglePlanks, BlockId::JungleSlab, BlockId::JungleStairs),
        (BlockId::BirchPlanks, BlockId::BirchSlab, BlockId::BirchStairs),
        (BlockId::Stone, BlockId::StoneSlab, BlockId::StoneStairs),
        (BlockId::Bricks, BlockId::BrickSlab, BlockId::BrickStairs),
        (BlockId::Cobblestone, BlockId::CobblestoneSlab, BlockId::CobblestoneStairs),
        (BlockId::MossyCobblestone, BlockId::MossyCobblestoneSlab, BlockId::MossyCobblestoneStairs),
        (BlockId::DarkStone, BlockId::DarkStoneSlab, BlockId::DarkStoneStairs),
        (BlockId::DarkCobblestone, BlockId::DarkCobblestoneSlab, BlockId::DarkCobblestoneStairs),
        (BlockId::BlackStone, BlockId::BlackStoneSlab, BlockId::BlackStoneStairs),
        (BlockId::BlackCobblestone, BlockId::BlackCobblestoneSlab, BlockId::BlackCobblestoneStairs),
        (BlockId::Sandstone, BlockId::SandstoneSlab, BlockId::SandstoneStairs),
    ] {
        book.add(Recipe::new(3, 1, vec![Some(mat), Some(mat), Some(mat)], slab, 6));
        book.add(Recipe::new(
            3, 3,
            vec![
                Some(mat), None, None,
                Some(mat), Some(mat), None,
                Some(mat), Some(mat), Some(mat),
            ],
            stairs, 4,
        ));
        book.add(Recipe::new(
            3, 3,
            vec![
                None, None, Some(mat),
                None, Some(mat), Some(mat),
                Some(mat), Some(mat), Some(mat),
            ],
            stairs, 4,
        ));
    }

    // Clay, bricks, sandstone, bookshelf, mossy stone, ladder, door, TNT
    book.add(recipe!(2, 2, [ClayBall, ClayBall, ClayBall, ClayBall] => Clay * 1));
    book.add(recipe!(Clay => ClayBall * 4));
    book.add(recipe!(2, 2, [Brick, Brick, Brick, Brick] => Bricks * 1));
    book.add(recipe!(2, 2, [Retherrack, Retherrack, Retherrack, Retherrack] => RetherBricks * 4));
    book.add(recipe!(2, 2, [Sand, Sand, Sand, Sand] => Sandstone * 1));
    for plank in [BlockId::Planks, BlockId::SprucePlanks, BlockId::JunglePlanks, BlockId::BirchPlanks] {
        book.add(Recipe::new(
            3, 3,
            vec![
                Some(plank), Some(plank), Some(plank),
                Some(BlockId::Wheat), Some(BlockId::Wheat), Some(BlockId::Wheat),
                Some(plank), Some(plank), Some(plank),
            ],
            BlockId::Bookshelf, 1,
        ));
        book.add(Recipe::new(2, 3, vec![Some(plank); 6], BlockId::Door, 1));
        if plank != BlockId::Planks {
            for &wool in &BlockId::WOOL_BLOCKS {
                book.add(Recipe::new(
                    3, 2,
                    vec![Some(wool), Some(wool), Some(wool), Some(plank), Some(plank), Some(plank)],
                    BlockId::Bed, 1,
                ));
            }
        }
    }
    book.add(recipe!(1, 2, [Cobblestone, Leaves] => MossyCobblestone * 1));
    book.add(recipe!(2, 1, [Cobblestone, Leaves] => MossyCobblestone * 1));
    book.add(recipe!(3, 3, [Stick, _, Stick, Stick, Stick, Stick, Stick, _, Stick] => Ladder * 3));
    book.add(recipe!(3, 2, [IronIngot, IronIngot, IronIngot, IronIngot, IronIngot, IronIngot] => IronBars * 16));
    book.add(recipe!(2, 2, [Sand, Dirt, Dirt, Sand] => Tnt * 1));
    book.add(recipe!(2, 2, [Gunpowder, Sand, Sand, Gunpowder] => Tnt * 1));

    // RustStone circuits & mechanics
    book.add(recipe!(3, 3, [RustStone, RustStone, RustStone, RustStone, RustStone, RustStone, RustStone, RustStone, RustStone] => RustStoneBlock * 1));
    book.add(recipe!(RustStoneBlock => RustStone * 9));
    book.add(recipe!(3, 3, [_, RustStone, _, RustStone, Glass, RustStone, _, RustStone, _] => RustStoneLamp * 1));
    book.add(recipe!(3, 3, [Stone, RustStone, Stone, RustStone, Torch, RustStone, Stone, RustStone, Stone] => RustStoneLamp * 1));
    book.add(recipe!(3, 3, [IronBlock, IronBlock, IronBlock, _, IronBlock, _, _, _, _] => IronGolemSpawnEgg * 1));
    book.add(recipe!(3, 3, [_, _, _, IronBlock, IronBlock, IronBlock, _, IronBlock, _] => IronGolemSpawnEgg * 1));
    for base in [
        BlockId::Stone, BlockId::Cobblestone, BlockId::DarkStone, BlockId::DarkCobblestone,
        BlockId::BlackStone, BlockId::BlackCobblestone, BlockId::Planks,
        BlockId::SprucePlanks, BlockId::JunglePlanks, BlockId::BirchPlanks,
    ] {
        book.add(Recipe::new(1, 2, vec![Some(BlockId::Stick), Some(base)], BlockId::Lever, 1));
        book.add(Recipe::new(1, 1, vec![Some(base)], BlockId::Button, 1));
        book.add(Recipe::new(2, 1, vec![Some(base), Some(base)], BlockId::PressurePlate, 1));
    }
}
