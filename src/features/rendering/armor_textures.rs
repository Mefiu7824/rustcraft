//! Procedural 64x64 per-piece alpha-cutout armor texture sheets (Leather, Iron, Gold, Diamond).
//! Zero platform `#[cfg]`; sampled via `RustcraftSkin` so helmet visors, sleeves, and cuffs stay transparent.

use std::sync::OnceLock;

use crate::features::blocks::BlockId;
use crate::features::player::{RustcraftSkin, SkinModelVariant, SKIN_RGBA_LEN, SKIN_WIDTH};

use super::skin_parts::{SkinBoxUvs, SkinFaceUv};

/// Supported armor tier materials mapped from armor item `BlockId`s.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ArmorMaterial {
    Leather,
    Iron,
    Gold,
    Diamond,
}

impl ArmorMaterial {
    /// Maps an armor item block identifier to its corresponding `ArmorMaterial`.
    #[inline]
    pub fn from_block(block: BlockId) -> Option<Self> {
        match block {
            BlockId::LeatherHelmet
            | BlockId::LeatherChestplate
            | BlockId::LeatherLeggings
            | BlockId::LeatherBoots => Some(Self::Leather),
            BlockId::IronHelmet
            | BlockId::IronChestplate
            | BlockId::IronLeggings
            | BlockId::IronBoots => Some(Self::Iron),
            BlockId::GoldHelmet
            | BlockId::GoldChestplate
            | BlockId::GoldLeggings
            | BlockId::GoldBoots => Some(Self::Gold),
            BlockId::DiamondHelmet
            | BlockId::DiamondChestplate
            | BlockId::DiamondLeggings
            | BlockId::DiamondBoots => Some(Self::Diamond),
            _ => None,
        }
    }
}

/// UV cuboids on each 64x64 armor sheet (non-overlapping across all armor pieces).
pub const HELMET_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(0, 0, 8, 8, 8);
pub const CHEST_TORSO_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(16, 16, 8, 12, 4);
pub const CHEST_ARM_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(40, 16, 4, 12, 4);
pub const LEGGINGS_WAIST_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(16, 32, 8, 4, 4);
pub const LEGGINGS_LEG_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(0, 16, 4, 12, 4);
pub const BOOTS_UVS: SkinBoxUvs = SkinBoxUvs::mc_box(0, 32, 4, 12, 4);

#[derive(Copy, Clone)]
struct ArmorPalette {
    base: [u8; 3],
    highlight: [u8; 3],
    shadow: [u8; 3],
    trim: [u8; 3],
    buckle: [u8; 3],
}

impl ArmorPalette {
    const fn for_material(material: ArmorMaterial) -> Self {
        match material {
            ArmorMaterial::Leather => Self {
                base: [152, 92, 50],
                highlight: [178, 114, 66],
                shadow: [112, 64, 32],
                trim: [88, 48, 24],
                buckle: [196, 186, 148],
            },
            ArmorMaterial::Iron => Self {
                base: [208, 212, 220],
                highlight: [238, 242, 248],
                shadow: [154, 160, 172],
                trim: [116, 122, 134],
                buckle: [242, 244, 248],
            },
            ArmorMaterial::Gold => Self {
                base: [242, 206, 56],
                highlight: [255, 242, 122],
                shadow: [188, 142, 24],
                trim: [148, 102, 16],
                buckle: [255, 248, 180],
            },
            ArmorMaterial::Diamond => Self {
                base: [64, 222, 230],
                highlight: [148, 250, 252],
                shadow: [32, 166, 182],
                trim: [20, 122, 140],
                buckle: [208, 254, 255],
            },
        }
    }
}

/// Returns the cached 64x64 RGBA armor texture sheet for `material`.
pub fn armor_overlay_skin(material: ArmorMaterial) -> &'static RustcraftSkin {
    static LEATHER: OnceLock<RustcraftSkin> = OnceLock::new();
    static IRON: OnceLock<RustcraftSkin> = OnceLock::new();
    static GOLD: OnceLock<RustcraftSkin> = OnceLock::new();
    static DIAMOND: OnceLock<RustcraftSkin> = OnceLock::new();

    let cell = match material {
        ArmorMaterial::Leather => &LEATHER,
        ArmorMaterial::Iron => &IRON,
        ArmorMaterial::Gold => &GOLD,
        ArmorMaterial::Diamond => &DIAMOND,
    };
    cell.get_or_init(|| build_armor_sheet(material))
}

#[inline]
fn set_px(rgba: &mut [u8; SKIN_RGBA_LEN], rect: SkinFaceUv, lx: usize, ly: usize, rgb: [u8; 3]) {
    if lx < rect.w as usize && ly < rect.h as usize {
        let px = rect.x as usize + lx;
        let py = rect.y as usize + ly;
        let idx = (py * SKIN_WIDTH + px) * 4;
        rgba[idx] = rgb[0];
        rgba[idx + 1] = rgb[1];
        rgba[idx + 2] = rgb[2];
        rgba[idx + 3] = 255;
    }
}

#[inline]
fn fill_rect(
    rgba: &mut [u8; SKIN_RGBA_LEN],
    rect: SkinFaceUv,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    rgb: [u8; 3],
) {
    for ly in y0..y0 + h {
        for lx in x0..x0 + w {
            set_px(rgba, rect, lx, ly, rgb);
        }
    }
}

fn paint_helmet(rgba: &mut [u8; SKIN_RGBA_LEN], pal: ArmorPalette) {
    // Crown (top 8x8): beveled dome highlight
    fill_rect(rgba, HELMET_UVS.top, 0, 0, 8, 8, pal.base);
    fill_rect(rgba, HELMET_UVS.top, 0, 0, 8, 1, pal.trim);
    fill_rect(rgba, HELMET_UVS.top, 0, 7, 8, 1, pal.shadow);
    fill_rect(rgba, HELMET_UVS.top, 0, 1, 1, 6, pal.shadow);
    fill_rect(rgba, HELMET_UVS.top, 7, 1, 1, 6, pal.shadow);
    fill_rect(rgba, HELMET_UVS.top, 2, 2, 4, 4, pal.highlight);

    // Front visor cutout (8x8): brow band + noseguard + temple strips, open eyes & mouth
    fill_rect(rgba, HELMET_UVS.front, 0, 0, 8, 2, pal.base);
    fill_rect(rgba, HELMET_UVS.front, 0, 0, 8, 1, pal.highlight);
    fill_rect(rgba, HELMET_UVS.front, 0, 1, 8, 1, pal.trim);
    fill_rect(rgba, HELMET_UVS.front, 3, 2, 2, 1, pal.shadow);
    fill_rect(rgba, HELMET_UVS.front, 0, 2, 1, 3, pal.shadow);
    fill_rect(rgba, HELMET_UVS.front, 7, 2, 1, 3, pal.shadow);

    // Left/Right side guards (note UV horizontal flip: right front is lx=4..8, left front is lx=0..4)
    for &(rect, back_x0, front_x0) in &[
        (HELMET_UVS.right, 0usize, 4usize),
        (HELMET_UVS.left, 4usize, 0usize),
    ] {
        fill_rect(rgba, rect, 0, 0, 8, 3, pal.base);
        fill_rect(rgba, rect, 0, 0, 8, 1, pal.highlight);
        fill_rect(rgba, rect, back_x0, 3, 4, 3, pal.base);
        fill_rect(rgba, rect, back_x0, 5, 4, 1, pal.trim);
        fill_rect(rgba, rect, front_x0, 3, 4, 1, pal.shadow);
    }

    // Back neck guard
    fill_rect(rgba, HELMET_UVS.back, 0, 0, 8, 6, pal.base);
    fill_rect(rgba, HELMET_UVS.back, 0, 0, 8, 1, pal.highlight);
    fill_rect(rgba, HELMET_UVS.back, 0, 5, 8, 1, pal.trim);
}

fn paint_chestplate(rgba: &mut [u8; SKIN_RGBA_LEN], pal: ArmorPalette) {
    // Top shoulder straps (leave 4 middle columns open for neck)
    fill_rect(rgba, CHEST_TORSO_UVS.top, 0, 0, 2, 4, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.top, 6, 0, 2, 4, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.top, 0, 0, 2, 1, pal.highlight);
    fill_rect(rgba, CHEST_TORSO_UVS.top, 6, 0, 2, 1, pal.highlight);

    // Front breastplate with V-neck cutout & trim
    fill_rect(rgba, CHEST_TORSO_UVS.front, 0, 0, 2, 2, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 6, 0, 2, 2, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 0, 2, 8, 10, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 2, 2, 4, 1, pal.trim);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 1, 3, 6, 4, pal.highlight);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 0, 2, 1, 10, pal.shadow);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 7, 2, 1, 10, pal.shadow);
    fill_rect(rgba, CHEST_TORSO_UVS.front, 0, 11, 8, 1, pal.trim);

    // Backplate
    fill_rect(rgba, CHEST_TORSO_UVS.back, 0, 0, 2, 1, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.back, 6, 0, 2, 1, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.back, 0, 1, 8, 11, pal.base);
    fill_rect(rgba, CHEST_TORSO_UVS.back, 2, 1, 4, 1, pal.trim);
    fill_rect(rgba, CHEST_TORSO_UVS.back, 2, 3, 4, 5, pal.shadow);
    fill_rect(rgba, CHEST_TORSO_UVS.back, 0, 11, 8, 1, pal.trim);

    // Sides (underarm ribs)
    for rect in [CHEST_TORSO_UVS.left, CHEST_TORSO_UVS.right] {
        fill_rect(rgba, rect, 0, 2, 4, 10, pal.shadow);
        fill_rect(rgba, rect, 1, 3, 2, 7, pal.base);
        fill_rect(rgba, rect, 0, 11, 4, 1, pal.trim);
    }

    // Upper-arm pauldrons (rows 0..6 opaque; forearms 6..12 transparent)
    fill_rect(rgba, CHEST_ARM_UVS.top, 0, 0, 4, 4, pal.highlight);
    fill_rect(rgba, CHEST_ARM_UVS.top, 0, 0, 4, 1, pal.trim);
    for rect in [
        CHEST_ARM_UVS.front,
        CHEST_ARM_UVS.back,
        CHEST_ARM_UVS.left,
        CHEST_ARM_UVS.right,
    ] {
        fill_rect(rgba, rect, 0, 0, 4, 6, pal.base);
        fill_rect(rgba, rect, 0, 0, 4, 2, pal.highlight);
        fill_rect(rgba, rect, 0, 5, 4, 1, pal.trim);
    }
}

fn paint_leggings(rgba: &mut [u8; SKIN_RGBA_LEN], pal: ArmorPalette) {
    // Waistband & belt buckle (8x4 front/back, 4x4 sides; top/bottom transparent)
    for rect in [
        LEGGINGS_WAIST_UVS.front,
        LEGGINGS_WAIST_UVS.back,
        LEGGINGS_WAIST_UVS.left,
        LEGGINGS_WAIST_UVS.right,
    ] {
        fill_rect(rgba, rect, 0, 0, rect.w as usize, rect.h as usize, pal.shadow);
        fill_rect(rgba, rect, 0, 0, rect.w as usize, 1, pal.trim);
        fill_rect(rgba, rect, 0, 1, rect.w as usize, 2, pal.base);
    }
    fill_rect(rgba, LEGGINGS_WAIST_UVS.front, 3, 1, 2, 2, pal.buckle);

    // Thigh / knee armor (rows 0..8 opaque; ankles 8..12 transparent)
    for rect in [
        LEGGINGS_LEG_UVS.front,
        LEGGINGS_LEG_UVS.back,
        LEGGINGS_LEG_UVS.left,
        LEGGINGS_LEG_UVS.right,
    ] {
        fill_rect(rgba, rect, 0, 0, 4, 8, pal.base);
        fill_rect(rgba, rect, 0, 0, 4, 2, pal.highlight);
        fill_rect(rgba, rect, 0, 7, 4, 1, pal.trim);
    }
}

fn paint_boots(rgba: &mut [u8; SKIN_RGBA_LEN], pal: ArmorPalette) {
    // Lower shin & foot armor (rows 0..7 transparent; rows 7..12 opaque)
    for rect in [
        BOOTS_UVS.front,
        BOOTS_UVS.back,
        BOOTS_UVS.left,
        BOOTS_UVS.right,
    ] {
        fill_rect(rgba, rect, 0, 7, 4, 5, pal.base);
        fill_rect(rgba, rect, 0, 7, 4, 1, pal.trim);
        fill_rect(rgba, rect, 0, 8, 4, 2, pal.highlight);
        fill_rect(rgba, rect, 0, 10, 4, 2, pal.shadow);
    }
    fill_rect(rgba, BOOTS_UVS.bottom, 0, 0, 4, 4, pal.trim);
}

fn build_armor_sheet(material: ArmorMaterial) -> RustcraftSkin {
    let mut rgba = Box::new([0u8; SKIN_RGBA_LEN]);
    let pal = ArmorPalette::for_material(material);
    paint_helmet(&mut rgba, pal);
    paint_chestplate(&mut rgba, pal);
    paint_leggings(&mut rgba, pal);
    paint_boots(&mut rgba, pal);
    RustcraftSkin::from_rgba(SkinModelVariant::Classic, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_face(
        skin: &RustcraftSkin,
        rect: SkinFaceUv,
        lx: usize,
        ly: usize,
    ) -> [u8; 4] {
        skin.sample_rgba(rect.x as usize + lx, rect.y as usize + ly)
    }

    #[test]
    fn armor_material_maps_all_sixteen_items_and_rejects_others() {
        for (block, expected) in [
            (BlockId::LeatherHelmet, ArmorMaterial::Leather),
            (BlockId::LeatherChestplate, ArmorMaterial::Leather),
            (BlockId::LeatherLeggings, ArmorMaterial::Leather),
            (BlockId::LeatherBoots, ArmorMaterial::Leather),
            (BlockId::IronHelmet, ArmorMaterial::Iron),
            (BlockId::IronChestplate, ArmorMaterial::Iron),
            (BlockId::IronLeggings, ArmorMaterial::Iron),
            (BlockId::IronBoots, ArmorMaterial::Iron),
            (BlockId::GoldHelmet, ArmorMaterial::Gold),
            (BlockId::GoldChestplate, ArmorMaterial::Gold),
            (BlockId::GoldLeggings, ArmorMaterial::Gold),
            (BlockId::GoldBoots, ArmorMaterial::Gold),
            (BlockId::DiamondHelmet, ArmorMaterial::Diamond),
            (BlockId::DiamondChestplate, ArmorMaterial::Diamond),
            (BlockId::DiamondLeggings, ArmorMaterial::Diamond),
            (BlockId::DiamondBoots, ArmorMaterial::Diamond),
        ] {
            assert_eq!(ArmorMaterial::from_block(block), Some(expected));
        }
        assert_eq!(ArmorMaterial::from_block(BlockId::Air), None);
        assert_eq!(ArmorMaterial::from_block(BlockId::DiamondSword), None);
        assert_eq!(ArmorMaterial::from_block(BlockId::Leather), None);
    }

    #[test]
    fn helmet_sheet_leaves_face_and_bottom_transparent() {
        let sheet = armor_overlay_skin(ArmorMaterial::Diamond);
        // Brow band opaque
        assert_eq!(sample_face(sheet, HELMET_UVS.front, 2, 0)[3], 255);
        assert_eq!(sample_face(sheet, HELMET_UVS.front, 5, 1)[3], 255);
        // Eye & mouth opening transparent so player's face remains visible
        assert_eq!(sample_face(sheet, HELMET_UVS.front, 2, 4)[3], 0);
        assert_eq!(sample_face(sheet, HELMET_UVS.front, 5, 4)[3], 0);
        assert_eq!(sample_face(sheet, HELMET_UVS.front, 3, 6)[3], 0);
        // Bottom face open
        assert_eq!(sample_face(sheet, HELMET_UVS.bottom, 3, 3)[3], 0);
    }

    #[test]
    fn armor_piece_uvs_cover_only_intended_limb_regions() {
        let sheet = armor_overlay_skin(ArmorMaterial::Iron);
        // Chestplate arm: upper pauldron opaque, forearm transparent
        assert_eq!(sample_face(sheet, CHEST_ARM_UVS.front, 1, 1)[3], 255);
        assert_eq!(sample_face(sheet, CHEST_ARM_UVS.front, 1, 9)[3], 0);
        // Leggings: thigh opaque, ankle transparent
        assert_eq!(sample_face(sheet, LEGGINGS_LEG_UVS.front, 1, 2)[3], 255);
        assert_eq!(sample_face(sheet, LEGGINGS_LEG_UVS.front, 1, 10)[3], 0);
        // Boots: shin/upper leg transparent, foot & sole opaque
        assert_eq!(sample_face(sheet, BOOTS_UVS.front, 1, 2)[3], 0);
        assert_eq!(sample_face(sheet, BOOTS_UVS.front, 1, 9)[3], 255);
        assert_eq!(sample_face(sheet, BOOTS_UVS.bottom, 1, 1)[3], 255);
    }
}
