//! Proceduralne rysowanie ikon 16x16 przedmiotów i bloków w slotach ekwipunku oraz na hotbarze.

pub(super) mod blocks_misc;
pub(super) mod food_mobs;
pub(super) mod gear;

use crate::features::blocks::BlockId;
use crate::features::ui::draw::fill_rect;

pub(super) struct IconGrid<'a> {
    pub buffer: &'a mut [u32],
    pub buf_w: usize,
    pub buf_h: usize,
    pub x: i32,
    pub y: i32,
    pub size: i32,
    pub ox: i32,
    pub oy: i32,
}

impl<'a> IconGrid<'a> {
    #[inline]
    pub fn px(&mut self, lx: i32, ly: i32, col: u32) {
        if (0..16).contains(&lx) && (0..16).contains(&ly) {
            let render_size = self.size.max(16);
            let x0 = self.ox + lx * render_size / 16;
            let y0 = self.oy + ly * render_size / 16;
            let x1 = self.ox + (lx + 1) * render_size / 16;
            let y1 = self.oy + (ly + 1) * render_size / 16;
            fill_rect(
                self.buffer,
                self.buf_w,
                self.buf_h,
                x0,
                y0,
                x1 - x0,
                y1 - y0,
                col,
            );
        }
    }

    #[inline]
    pub fn pts(&mut self, col: u32, points: &[(i32, i32)]) {
        for &(lx, ly) in points {
            self.px(lx, ly, col);
        }
    }
}

pub fn draw_item_icon(buffer: &mut [u32], buf_w: usize, buf_h: usize, block: BlockId, x: i32, y: i32, size: i32) {
    let render_size = size.max(16);
    let ox = x + (size - render_size) / 2;
    let oy = y + (size - render_size) / 2;
    let mut g = IconGrid {
        buffer,
        buf_w,
        buf_h,
        x,
        y,
        size,
        ox,
        oy,
    };

    if gear::draw_gear_icon(&mut g, block) {
        return;
    }
    if food_mobs::draw_food_mob_icon(&mut g, block) {
        return;
    }
    blocks_misc::draw_block_or_misc_icon(&mut g, block);
}

#[cfg(test)]
mod tests {
    use super::draw_item_icon;
    use crate::features::blocks::BlockId;

    #[test]
    fn icon_detail_scales_to_the_available_slot_size() {
        let mut small = vec![0; 20 * 20];
        let mut large = vec![0; 40 * 40];
        draw_item_icon(&mut small, 20, 20, BlockId::Stone, 2, 2, 16);
        draw_item_icon(&mut large, 40, 40, BlockId::Stone, 2, 2, 36);

        let occupied = |pixels: &[u32]| pixels.iter().filter(|&&pixel| pixel != 0).count();
        assert!(occupied(&large) > occupied(&small));
    }

    #[test]
    fn generic_block_icon_shows_shaded_faces() {
        let mut pixels = vec![0; 16 * 16];
        draw_item_icon(&mut pixels, 16, 16, BlockId::Stone, 0, 0, 16);
        pixels.sort_unstable();
        pixels.dedup();
        assert!(pixels.iter().filter(|&&pixel| pixel != 0).count() >= 4);
    }
}
