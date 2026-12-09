//! Autorytatywne dropy po zniszczeniu bloku w `ServerCore`; klient nigdy nie decyduje, co wypada.
//! Wejscie: poprzedni blok, pozycja, narzedzie w rece gracza; wyjscie: `ServerItemEntity` w `core.entities`.

use crate::core::math::{IVec3, Vec3};
use crate::features::blocks::BlockId;
use crate::features::world::{DimensionId, CROP_MAX_STAGE};

use super::core::ServerCore;

fn hash_seed(pos: IVec3) -> u32 {
    ((pos.x as u32).wrapping_mul(73856093)
        ^ (pos.y as u32).wrapping_mul(19349663)
        ^ (pos.z as u32).wrapping_mul(83492791))
        % 1000
}

/// Czysta funkcja: lista `(blok, ilosc)` wypadajaca z `broken` przy danym narzedziu i metadanych (np. stadium uprawy `0..=7`).
pub(super) fn compute_break_drops_with_meta(
    broken: BlockId,
    meta: u8,
    seed: u32,
    held: Option<BlockId>,
) -> Vec<(BlockId, u8)> {
    if !broken.can_harvest_with_tool(held) {
        return Vec::new();
    }
    if let Some((id, count)) = crate::features::modding::get_custom_block_drop(broken) {
        return vec![(id, count)];
    }
    let one = |b: BlockId| vec![(b, 1u8)];
    let is_mature_crop = meta >= CROP_MAX_STAGE;
    match broken {
        BlockId::Glass => Vec::new(),
        BlockId::Leaves | BlockId::SnowLeaves | BlockId::CherryLeaves | BlockId::AutumnLeaves => {
            if seed % 20 == 0 {
                one(BlockId::Apple)
            } else if seed % 10 == 1 {
                one(BlockId::Sapling)
            } else {
                Vec::new()
            }
        }
        BlockId::SpruceLeaves => {
            if seed % 10 == 1 { one(BlockId::SpruceSapling) } else { Vec::new() }
        }
        BlockId::JungleLeaves => {
            if seed % 10 == 1 { one(BlockId::JungleSapling) } else { Vec::new() }
        }
        BlockId::BirchLeaves => {
            if seed % 24 == 0 {
                one(BlockId::Apple)
            } else if seed % 10 == 1 {
                one(BlockId::BirchSapling)
            } else {
                Vec::new()
            }
        }
        BlockId::Grass => one(if seed % 8 == 0 { BlockId::WheatSeeds } else { BlockId::Dirt }),
        BlockId::WheatCrop => {
            if is_mature_crop {
                let mut drops = vec![(BlockId::Wheat, 1u8)];
                let seeds = (seed % 4) as u8;
                if seeds > 0 {
                    drops.push((BlockId::WheatSeeds, seeds));
                }
                drops
            } else {
                one(BlockId::WheatSeeds)
            }
        }
        BlockId::CarrotCrop => {
            if is_mature_crop {
                vec![(BlockId::Carrot, 1 + (seed % 4) as u8)]
            } else {
                one(BlockId::Carrot)
            }
        }
        BlockId::PotatoCrop => {
            if is_mature_crop {
                vec![(BlockId::Potato, 1 + (seed % 4) as u8)]
            } else {
                one(BlockId::Potato)
            }
        }
        BlockId::RustStoneOre => vec![(BlockId::RustStone, 4 + (seed % 2) as u8)],
        BlockId::RustStoneWireLit => one(BlockId::RustStone),
        BlockId::RustStoneLampLit => one(BlockId::RustStoneLamp),
        BlockId::LeverOn => one(BlockId::Lever),
        BlockId::ButtonPressed => one(BlockId::Button),
        BlockId::PressurePlatePressed => one(BlockId::PressurePlate),
        BlockId::Farmland | BlockId::FarmlandWet => one(BlockId::Dirt),
        BlockId::Door | BlockId::DoorOpen => one(BlockId::Door),
        BlockId::FurnaceLit => one(BlockId::Furnace),
        BlockId::Seagrass => {
            if held == Some(BlockId::Shears) {
                one(BlockId::Seagrass)
            } else {
                Vec::new()
            }
        }
        BlockId::DiamondOre => one(BlockId::Diamond),
        BlockId::EmeraldOre => one(BlockId::Emerald),
        BlockId::RetherQuartzOre => one(BlockId::RetherQuartz),
        BlockId::Clay => vec![(BlockId::ClayBall, 4)],
        BlockId::Gravel => one(if seed % 10 == 0 { BlockId::Flint } else { BlockId::Gravel }),
        BlockId::Stone => one(BlockId::Cobblestone),
        BlockId::DarkStone => one(BlockId::DarkCobblestone),
        BlockId::BlackStone => one(BlockId::BlackCobblestone),
        BlockId::Obsidian => {
            if held == Some(BlockId::DiamondPickaxe) {
                one(BlockId::Obsidian)
            } else {
                Vec::new()
            }
        }
        other => one(other),
    }
}

#[cfg(test)]
pub(super) fn compute_break_drops(
    broken: BlockId,
    seed: u32,
    held: Option<BlockId>,
) -> Vec<(BlockId, u8)> {
    compute_break_drops_with_meta(broken, 0, seed, held)
}

/// Spawnuje dropy bloku na podanej pozycji (uzywane przy kopaniu, kaskadowym niszczeniu i opadaniu lisci).
pub(super) fn spawn_block_drops_at(
    core: &mut ServerCore,
    dim: DimensionId,
    pos: IVec3,
    broken: BlockId,
    meta: u8,
    held: Option<BlockId>,
) {
    let seed = hash_seed(pos);
    let rx = ((seed % 100) as f32 / 100.0 - 0.5) * 1.8;
    let rz = (((seed / 10) % 100) as f32 / 100.0 - 0.5) * 1.8;
    let center = Vec3::new(pos.x as f32 + 0.5, pos.y as f32 + 0.5, pos.z as f32 + 0.5);
    for (block, count) in compute_break_drops_with_meta(broken, meta, seed, held) {
        core.entities
            .spawn_item(dim, center, Vec3::new(rx, 3.2, rz), block, count);
    }
}

/// Wywolywane z `handle_block_change`: gracz w Survival zniszczyl `prev_block` na `pos`.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_break_drops(
    core: &mut ServerCore,
    player_id: u32,
    dim: DimensionId,
    pos: IVec3,
    prev_block: BlockId,
    prev_meta: u8,
    new_block: BlockId,
) {
    if !matches!(new_block, BlockId::Air | BlockId::Water)
        || matches!(prev_block, BlockId::Air | BlockId::Water | BlockId::Lava)
    {
        return;
    }
    let Some(p) = core.players.get(&player_id) else {
        return;
    };
    if p.gamemode != 0 {
        return;
    }
    let held = p.held_block();

    // Lozka i drzwi to dwa bloki: drop tylko za pierwsza polowke (druga nie ma juz sasiada).
    let has_mate = match prev_block {
        BlockId::Bed => {
            super::inventory_use::find_bed_mate(core, dim, pos, prev_meta).is_some()
        }
        BlockId::Door | BlockId::DoorOpen => [IVec3::new(0, 1, 0), IVec3::new(0, -1, 0)]
            .iter()
            .any(|&o| matches!(core.world.get_block(dim, pos + o), BlockId::Door | BlockId::DoorOpen)),
        _ => true,
    };
    if !has_mate {
        return;
    }

    spawn_block_drops_at(core, dim, pos, prev_block, prev_meta, held);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stone_needs_pickaxe_and_drops_cobblestone() {
        assert!(compute_break_drops(BlockId::Stone, 5, None).is_empty());
        let drops = compute_break_drops(BlockId::Stone, 5, Some(BlockId::WoodenPickaxe));
        assert_eq!(drops, vec![(BlockId::Cobblestone, 1)]);
    }

    #[test]
    fn obsidian_requires_diamond_pickaxe() {
        assert!(compute_break_drops(BlockId::Obsidian, 0, Some(BlockId::IronPickaxe)).is_empty());
        assert_eq!(
            compute_break_drops(BlockId::Obsidian, 0, Some(BlockId::DiamondPickaxe)),
            vec![(BlockId::Obsidian, 1)]
        );
    }

    #[test]
    fn crops_drop_immature_vs_mature_harvest_tables_and_leaves_drop_saplings() {
        assert_eq!(
            compute_break_drops_with_meta(BlockId::WheatCrop, 3, 2, None),
            vec![(BlockId::WheatSeeds, 1)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::WheatCrop, CROP_MAX_STAGE, 3, None),
            vec![(BlockId::Wheat, 1), (BlockId::WheatSeeds, 3)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::WheatCrop, CROP_MAX_STAGE, 0, None),
            vec![(BlockId::Wheat, 1)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::CarrotCrop, 2, 3, None),
            vec![(BlockId::Carrot, 1)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::CarrotCrop, CROP_MAX_STAGE, 3, None),
            vec![(BlockId::Carrot, 4)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::PotatoCrop, 0, 2, None),
            vec![(BlockId::Potato, 1)]
        );
        assert_eq!(
            compute_break_drops_with_meta(BlockId::PotatoCrop, CROP_MAX_STAGE, 2, None),
            vec![(BlockId::Potato, 3)]
        );
        for leaf in [
            BlockId::Leaves,
            BlockId::SnowLeaves,
            BlockId::CherryLeaves,
            BlockId::AutumnLeaves,
        ] {
            assert_eq!(
                compute_break_drops_with_meta(leaf, 0, 1, None),
                vec![(BlockId::Sapling, 1)]
            );
            assert_eq!(
                compute_break_drops_with_meta(leaf, 0, 20, None),
                vec![(BlockId::Apple, 1)]
            );
        }
    }
}

