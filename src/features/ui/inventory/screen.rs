//! Renderowanie ekranu ekwipunku w trybach Creative i Survival, księgi receptur oraz podpowiedzi.

use std::collections::HashMap;

use crate::core::i18n::{current_language, Language};
use crate::features::blocks::BlockId;
use crate::features::net::protocol::ItemMetaEntry;
use crate::features::player::{GameMode, ItemStack, Player, RecipeBook};
use crate::features::ui::draw::{draw_cursor_pointer, fill_rect, pack_color};
use crate::features::ui::widgets::{Grid, Rect, UiCanvas};

use super::icons::draw_item_icon;
use super::layout::{
    creative_tab_label, filter_creative_blocks, InventoryLayout, InventorySlotTarget, CREATIVE_TABS,
};
use super::preview::{draw_armor_and_offhand_slots, draw_player_vitals_panel};
use crate::features::player::RustcraftSkin;
use crate::features::ui::skin_preview_3d::{draw_skin_preview_3d, SkinPreview3DParams};

fn draw_inventory_player_3d(
    ui: &mut UiCanvas<'_>,
    viewport: Rect,
    mouse_pos: Option<(f32, f32)>,
    armor: &[Option<ItemStack>; 4],
    local_skin: Option<&RustcraftSkin>,
    skin_slim: bool,
) {
    let cx = viewport.x as f32 + viewport.w as f32 * 0.5;
    let cy = viewport.y as f32 + viewport.h as f32 * 0.35;
    let (yaw, head_pitch) = if let Some((mx, my)) = mouse_pos {
        let dx = ((mx - cx) / 140.0).clamp(-1.0, 1.0);
        let dy = ((my - cy) / 140.0).clamp(-1.0, 1.0);
        (-dx * 0.75, -dy * 0.38)
    } else {
        (0.25, 0.0)
    };
    draw_skin_preview_3d(
        ui.buffer,
        ui.width,
        ui.height,
        viewport,
        SkinPreview3DParams {
            skin: local_skin,
            slim: skin_slim,
            armor,
            yaw,
            pitch: 0.06,
            head_pitch,
            idle_time: 0.0,
        },
    );
}

pub fn draw_trash_icon(buffer: &mut [u32], buf_w: usize, buf_h: usize, x: i32, y: i32) {
    let red_hi = pack_color(1.0, 0.40, 0.40);
    let red_body = pack_color(0.85, 0.20, 0.20);
    let red_dark = pack_color(0.50, 0.10, 0.10);

    fill_rect(buffer, buf_w, buf_h, x + 10, y + 4, 4, 2, red_hi);
    fill_rect(buffer, buf_w, buf_h, x + 6, y + 6, 12, 2, red_hi);
    fill_rect(buffer, buf_w, buf_h, x + 7, y + 9, 10, 12, red_body);
    fill_rect(buffer, buf_w, buf_h, x + 9, y + 10, 1, 10, red_dark);
    fill_rect(buffer, buf_w, buf_h, x + 11, y + 10, 1, 10, red_dark);
    fill_rect(buffer, buf_w, buf_h, x + 13, y + 10, 1, 10, red_dark);
}

fn draw_trash_slot(ui: &mut UiCanvas<'_>, rect: Rect, is_hovered: bool) {
    let trash_border = if is_hovered {
        pack_color(1.0, 0.25, 0.25)
    } else {
        pack_color(0.45, 0.18, 0.18)
    };
    ui.bordered_box(rect, 2, pack_color(0.16, 0.08, 0.08), trash_border);
    draw_trash_icon(ui.buffer, ui.width, ui.height, rect.x + 6, rect.y + 7);
}

fn draw_backpack_slots(
    ui: &mut UiCanvas<'_>,
    main_grid: Grid,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
) {
    for idx in 0..27 {
        let is_hovered = hovered_slot == Some(InventorySlotTarget::Main(idx));
        ui.inventory_slot(main_grid.slot(idx), player.inventory.main[idx], is_hovered, None);
    }
}

fn draw_hotbar_slots(
    ui: &mut UiCanvas<'_>,
    hotbar: Grid,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
    selected_border_color: u32,
) {
    for i in 0..10 {
        let is_hovered = hovered_slot == Some(InventorySlotTarget::Hotbar(i));
        let is_selected = player.selected_hotbar_slot as usize == i;
        let border_override = if is_selected && !is_hovered {
            Some(selected_border_color)
        } else {
            None
        };
        ui.inventory_slot(hotbar.slot(i), player.inventory.hotbar[i], is_hovered, border_override);
    }
}

fn draw_ghost_ingredient(ui: &mut UiCanvas<'_>, rect: Rect, block: BlockId) {
    ui.fill_alpha(rect.inset(2), pack_color(0.75, 0.18, 0.18), 0.35);
    ui.border(rect.inset(1), 1, pack_color(0.90, 0.32, 0.32));
    draw_item_icon(ui.buffer, ui.width, ui.height, block, rect.x + 6, rect.y + 6, 24);
}

fn recipe_ingredient_at_slot(
    recipe: &crate::features::player::Recipe,
    grid_dim: usize,
    slot_idx: usize,
) -> Option<BlockId> {
    if recipe.width > grid_dim || recipe.height > grid_dim {
        return None;
    }
    let row = slot_idx / grid_dim;
    let col = slot_idx % grid_dim;
    if row < recipe.height && col < recipe.width {
        recipe.pattern.get(row * recipe.width + col).copied().flatten()
    } else {
        None
    }
}

fn can_afford_recipe_now(
    player: &Player,
    recipe: &crate::features::player::Recipe,
    crafting_table_open: bool,
) -> bool {
    let grid: &[Option<ItemStack>] = if crafting_table_open {
        &player.inventory.crafting_3x3
    } else {
        &player.inventory.crafting_2x2
    };
    recipe.pattern.iter().flatten().all(|&ingredient| {
        let req = recipe.pattern.iter().filter(|s| **s == Some(ingredient)).count() as u16;
        let inv_cnt = player.inventory.count_item(ingredient);
        let grid_cnt: u16 = grid
            .iter()
            .flatten()
            .filter(|s| s.block == ingredient)
            .map(|s| s.count as u16)
            .sum();
        let held_cnt = player
            .inventory
            .held_item
            .filter(|s| s.block == ingredient)
            .map_or(0, |s| s.count as u16);
        inv_cnt + grid_cnt + held_cnt >= req
    })
}

fn draw_recipe_book_toggle_button(
    ui: &mut UiCanvas<'_>,
    layout: &InventoryLayout,
    recipe_book_open: bool,
    hovered_slot: Option<InventorySlotTarget>,
) {
    let recipe_button = layout.recipe_book_toggle_rect();
    let recipe_button_hovered = hovered_slot == Some(InventorySlotTarget::RecipeBookToggle);
    let recipe_button_color = if recipe_book_open {
        pack_color(0.46, 0.32, 0.10)
    } else if recipe_button_hovered {
        pack_color(0.28, 0.28, 0.33)
    } else {
        pack_color(0.18, 0.18, 0.22)
    };
    ui.fill(recipe_button, recipe_button_color);
    ui.fill(
        Rect::new(recipe_button.x, recipe_button.y, recipe_button.w, 1),
        pack_color(0.44, 0.44, 0.49),
    );
    ui.text(
        "RECIPE BOOK",
        recipe_button.x + 6,
        recipe_button.y + 6,
        1,
        1,
        pack_color(1.0, 0.88, 0.25),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_recipe_book_overlay(
    ui: &mut UiCanvas<'_>,
    layout: &InventoryLayout,
    player: &Player,
    recipes: &RecipeBook,
    visible_recipe_indices: &[usize],
    recipe_book_scroll: usize,
    recipe_book_status: Option<&str>,
    filter_craftable: bool,
    hovered_slot: Option<InventorySlotTarget>,
) {
    let panel = layout.recipe_book_panel_rect();
    ui.fill_alpha(panel.inset(2), pack_color(0.08, 0.08, 0.10), 0.99);
    ui.text("RECIPES", panel.x + 7, panel.y + 7, 1, 1, pack_color(1.0, 0.88, 0.25));

    let filter_rect = layout.recipe_book_filter_rect();
    let filter_hovered = hovered_slot == Some(InventorySlotTarget::RecipeBookFilterToggle);
    let filter_bg = if filter_craftable {
        pack_color(0.18, 0.42, 0.22)
    } else if filter_hovered {
        pack_color(0.28, 0.28, 0.34)
    } else {
        pack_color(0.18, 0.18, 0.22)
    };
    ui.bordered_box(filter_rect, 1, filter_bg, pack_color(0.48, 0.48, 0.54));
    let filter_label = if filter_craftable { "[CRAFT]" } else { "[ALL]" };
    let label_x = filter_rect.x + if filter_craftable { 3 } else { 9 };
    ui.text(filter_label, label_x, filter_rect.y + 3, 1, 1, pack_color(0.95, 0.95, 0.95));

    let rows_grid = layout.recipe_book_rows_grid();
    let max_chars = if layout.crafting_table_open { 14 } else { 19 };
    let first = recipe_book_scroll.min(visible_recipe_indices.len());
    for (row, &recipe_index) in visible_recipe_indices.iter().skip(first).take(5).enumerate() {
        let row_rect = rows_grid.slot(row);
        let is_hovered = hovered_slot == Some(InventorySlotTarget::RecipeEntry(recipe_index));
        if is_hovered {
            ui.fill(row_rect, pack_color(0.26, 0.24, 0.17));
        }
        if let Some(recipe) = recipes.recipes().get(recipe_index) {
            draw_item_icon(ui.buffer, ui.width, ui.height, recipe.result.block, row_rect.x + 1, row_rect.y, 13);
            let craftable = can_afford_recipe_now(player, recipe, layout.crafting_table_open);
            let name = recipe.result.block.display_name().to_uppercase();
            let visible_name: String = name.chars().take(max_chars).collect();
            let text_col = if craftable {
                pack_color(0.92, 0.94, 0.92)
            } else {
                pack_color(0.75, 0.45, 0.45)
            };
            ui.text(&visible_name, row_rect.x + 18, row_rect.y + 4, 1, 1, text_col);
        }
    }
    if visible_recipe_indices.is_empty() {
        let empty_msg = if filter_craftable {
            "No craftable items"
        } else {
            "Collect ingredients"
        };
        ui.text(empty_msg, panel.x + 6, panel.y + 35, 1, 1, pack_color(0.68, 0.68, 0.72));
    }
    let status = recipe_book_status.unwrap_or("[SHIFT] MAX | [WHEEL]");
    ui.text(status, panel.x + 6, panel.bottom() - 12, 1, 1, pack_color(0.72, 0.72, 0.76));
}

fn draw_crafting_2x2_slots(
    ui: &mut UiCanvas<'_>,
    craft_2x2: Grid,
    arrow_x: i32,
    arrow_y: i32,
    output_rect: Rect,
    player: &Player,
    recipes: &RecipeBook,
    hovered_slot: Option<InventorySlotTarget>,
    ghost_recipe: Option<&crate::features::player::Recipe>,
) {
    for idx in 0..4 {
        let is_hovered = hovered_slot == Some(InventorySlotTarget::Crafting2x2(idx));
        let slot_rect = craft_2x2.slot(idx);
        ui.inventory_slot(slot_rect, player.inventory.crafting_2x2[idx], is_hovered, None);
        if player.inventory.crafting_2x2[idx].is_none() {
            if let Some(block) = ghost_recipe.and_then(|r| recipe_ingredient_at_slot(r, 2, idx)) {
                draw_ghost_ingredient(ui, slot_rect, block);
            }
        }
    }
    ui.text("==>", arrow_x, arrow_y, 2, 1, pack_color(0.9, 0.85, 0.3));
    let result_item = recipes.match_grid(&player.inventory.crafting_2x2, 2, 2);
    ui.inventory_slot(
        output_rect,
        result_item,
        hovered_slot == Some(InventorySlotTarget::CraftingOutput),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_creative_screen(
    ui: &mut UiCanvas<'_>,
    layout: &InventoryLayout,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
    recipes: &RecipeBook,
    creative_search: &str,
    creative_search_focused: bool,
    mouse_pos: Option<(f32, f32)>,
    is_gamepad_active: bool,
    local_skin: Option<&RustcraftSkin>,
    skin_slim: bool,
) {
    let start_x = layout.start_x;
    let start_y = layout.start_y;
    let tabs_grid = layout.creative_tabs_grid();
    for i in 0..CREATIVE_TABS.len() {
        let label = creative_tab_label(i);
        let tab_rect = tabs_grid.slot(i);
        let is_active = player.creative_tab == i;
        let is_hovered = hovered_slot == Some(InventorySlotTarget::CreativeTab(i));

        let bg_color = if is_active {
            pack_color(0.20, 0.20, 0.24)
        } else if is_hovered {
            pack_color(0.16, 0.16, 0.19)
        } else {
            pack_color(0.10, 0.10, 0.12)
        };

        let border_top = if is_active {
            pack_color(1.0, 0.88, 0.2)
        } else if is_hovered {
            pack_color(0.65, 0.65, 0.70)
        } else {
            pack_color(0.30, 0.30, 0.34)
        };

        ui.fill(tab_rect, bg_color);
        ui.fill(Rect::new(tab_rect.x, tab_rect.y, tab_rect.w, 2), border_top);
        ui.fill(Rect::new(tab_rect.x, tab_rect.y, 2, tab_rect.h), border_top);
        ui.fill(Rect::new(tab_rect.right() - 2, tab_rect.y, 2, tab_rect.h), pack_color(0.06, 0.06, 0.08));

        let text_color = if is_active {
            pack_color(1.0, 0.95, 0.3)
        } else if is_hovered {
            pack_color(0.9, 0.9, 0.9)
        } else {
            pack_color(0.55, 0.55, 0.60)
        };
        ui.text_centered_x(label, tab_rect.center_x(), tab_rect.y + 8, 1, 1, text_color);
    }

    let win_rect = Rect::new(start_x - 8, start_y, 480, 360);
    ui.fill_alpha(win_rect, pack_color(0.14, 0.14, 0.16), 0.98);
    ui.bevel_border(win_rect, 3, pack_color(0.38, 0.38, 0.42), pack_color(0.05, 0.05, 0.06));

    if player.creative_tab < CREATIVE_TABS.len() - 1 {
        let has_query = !creative_search.trim().is_empty();
        let lang = current_language();
        let title = if has_query {
            match lang {
                Language::Polish => "WYNIKI WYSZUKIWANIA",
                Language::English => "SEARCH RESULTS",
            }
        } else {
            match (lang, player.creative_tab) {
                (Language::Polish, 0) => "BLOKI BUDOWLANE",
                (Language::Polish, 1) => "NARZEDZIA I WALKA",
                (Language::Polish, 2) => "RDZAWNIK I MECHANIZMY",
                (Language::Polish, 3) => "ROLNICTWO I UPRAWY",
                (Language::Polish, 4) => "WSZYSTKIE BLOKI I PRZEDMIOTY",
                (Language::English, 0) => "BUILDING BLOCKS",
                (Language::English, 1) => "TOOLS & COMBAT",
                (Language::English, 2) => "RUSTSTONE & MECHANISMS",
                (Language::English, 3) => "FARMING & CROPS",
                (Language::English, 4) => "ALL ITEMS & BLOCKS",
                _ => "",
            }
        };
        ui.text_white(title, start_x + 18, start_y + 16, 1, 1);

        let search_rect = layout.creative_search_rect();
        let search_hovered = hovered_slot == Some(InventorySlotTarget::CreativeSearchBox);
        let search_border = if creative_search_focused {
            pack_color(1.0, 0.85, 0.3)
        } else if search_hovered {
            pack_color(0.65, 0.65, 0.75)
        } else {
            pack_color(0.35, 0.38, 0.45)
        };
        ui.fill(search_rect, pack_color(0.10, 0.11, 0.14));
        ui.bevel_border(search_rect, 1, search_border, pack_color(0.18, 0.20, 0.24));
        let text_y = search_rect.y + (search_rect.h - 7) / 2;
        if creative_search.is_empty() {
            let placeholder = match lang {
                Language::Polish => "SZUKAJ...",
                Language::English => "SEARCH...",
            };
            if creative_search_focused {
                ui.text("_", search_rect.x + 7, text_y, 1, 1, pack_color(1.0, 0.95, 0.35));
                ui.text(placeholder, search_rect.x + 15, text_y, 1, 1, pack_color(0.48, 0.50, 0.58));
            } else {
                ui.text(placeholder, search_rect.x + 7, text_y, 1, 1, pack_color(0.48, 0.50, 0.58));
            }
        } else {
            let visible_q: String = creative_search.chars().rev().take(24).collect::<Vec<_>>().into_iter().rev().collect();
            let display_q = if creative_search_focused {
                format!("{}_", visible_q)
            } else {
                visible_q
            };
            ui.text(&display_q, search_rect.x + 7, text_y, 1, 1, pack_color(1.0, 0.95, 0.4));
        }

        if !creative_search.trim().is_empty() {
            let clear_rect = layout.creative_search_clear_rect();
            let clear_hovered = hovered_slot == Some(InventorySlotTarget::CreativeSearchClear);
            let clear_bg = if clear_hovered {
                pack_color(0.48, 0.18, 0.18)
            } else {
                pack_color(0.24, 0.14, 0.14)
            };
            ui.fill(clear_rect, clear_bg);
            ui.bevel_border(clear_rect, 1, pack_color(0.65, 0.30, 0.30), pack_color(0.14, 0.08, 0.08));
            ui.text_centered_x("X", clear_rect.center_x(), text_y, 1, 1, pack_color(1.0, 0.75, 0.75));
        }

        let blocks = filter_creative_blocks(player.creative_tab, creative_search);
        let total_rows = (blocks.len() + 8) / 9;
        let max_scroll = total_rows.saturating_sub(4);
        let scroll_row = player.creative_scroll.min(max_scroll);
        let scroll_offset = scroll_row * 9;

        let items_grid = layout.creative_items_grid();
        for cell_idx in 0..36 {
            let idx = scroll_offset + cell_idx;
            let cell = items_grid.slot(cell_idx);
            if idx < blocks.len() {
                let block = blocks[idx];
                let is_hovered = hovered_slot == Some(InventorySlotTarget::Creative(block.to_u8()));
                ui.inventory_slot(cell, Some(ItemStack::new(block, 64)), is_hovered, None);
            } else {
                ui.inventory_slot(cell, None, false, Some(pack_color(0.18, 0.18, 0.20)));
            }
        }
        if blocks.is_empty() {
            let empty_msg = match lang {
                Language::Polish => "BRAK WYNIKOW",
                Language::English => "NO MATCHES",
            };
            ui.text_centered_x(empty_msg, start_x + 193, start_y + 108, 1, 1, pack_color(0.65, 0.65, 0.72));
        }

        let sb_x = start_x + 404;
        let is_up_hover = hovered_slot == Some(InventorySlotTarget::CreativeScrollUp);
        let is_down_hover = hovered_slot == Some(InventorySlotTarget::CreativeScrollDown);

        let up_bg = if is_up_hover { pack_color(0.28, 0.28, 0.32) } else { pack_color(0.18, 0.18, 0.22) };
        ui.fill(Rect::new(sb_x, start_y + 36, 18, 16), up_bg);
        ui.fill(Rect::new(sb_x, start_y + 36, 18, 1), pack_color(0.4, 0.4, 0.45));
        ui.text("^", sb_x + 6, start_y + 40, 1, 1, pack_color(0.9, 0.9, 0.95));

        let track_y = start_y + 54;
        let track_h = 130;
        ui.fill(Rect::new(sb_x, track_y, 18, track_h), pack_color(0.10, 0.10, 0.12));
        ui.fill(Rect::new(sb_x, track_y, 1, track_h), pack_color(0.06, 0.06, 0.08));
        ui.fill(Rect::new(sb_x + 17, track_y, 1, track_h), pack_color(0.22, 0.22, 0.26));

        let thumb_h = if total_rows > 4 {
            ((track_h as f32 * 4.0 / total_rows as f32) as i32).clamp(24, track_h)
        } else {
            track_h
        };
        let thumb_y = if max_scroll > 0 {
            track_y + (scroll_row as f32 / max_scroll as f32 * (track_h - thumb_h) as f32) as i32
        } else {
            track_y
        };
        let thumb_rect = Rect::new(sb_x + 2, thumb_y, 14, thumb_h);
        ui.fill(thumb_rect, pack_color(0.38, 0.38, 0.44));
        ui.bevel_border(thumb_rect, 1, pack_color(0.55, 0.55, 0.62), pack_color(0.20, 0.20, 0.24));

        let down_bg = if is_down_hover { pack_color(0.28, 0.28, 0.32) } else { pack_color(0.18, 0.18, 0.22) };
        ui.fill(Rect::new(sb_x, start_y + 186, 18, 16), down_bg);
        ui.fill(Rect::new(sb_x, start_y + 186, 18, 1), pack_color(0.4, 0.4, 0.45));
        ui.text("v", sb_x + 6, start_y + 190, 1, 1, pack_color(0.9, 0.9, 0.95));

        if total_rows > 4 {
            let row_info = format!("{}/{}", scroll_row + 1, max_scroll + 1);
            ui.text_right(&row_info, sb_x + 18, start_y + 206, 1, 1, pack_color(0.60, 0.60, 0.65));
        }

        ui.fill(Rect::new(start_x + 16, start_y + 218, 432, 2), pack_color(0.25, 0.25, 0.28));
        ui.text("QUICK ACCESS HOTBAR", start_x + 16, start_y + 226, 1, 1, pack_color(0.85, 0.85, 0.4));
        ui.text("TRASH", start_x + 420, start_y + 226, 1, 1, pack_color(1.0, 0.4, 0.4));

        draw_hotbar_slots(ui, layout.hotbar_grid(242), player, hovered_slot, pack_color(0.4, 0.75, 1.0));
        draw_trash_slot(ui, layout.trash_rect(242), hovered_slot == Some(InventorySlotTarget::Trash));

        let creative_footer = if is_gamepad_active {
            "[A] TAKE (64) | [Y] TO HOTBAR | [X] DELETE | [B] CLOSE"
        } else {
            "LMB: TAKE (64) | SHIFT+LMB: TO HOTBAR | 1-0: SELECT SLOT | [E]/[ESC]: CLOSE"
        };
        ui.text(creative_footer, start_x + 16, start_y + 338, 1, 1, pack_color(0.7, 0.7, 0.75));
    } else {
        ui.text_white("SURVIVAL INVENTORY", start_x + 18, start_y + 14, 2, 1);

        let char_box = Rect::new(start_x + 18, start_y + 34, 180, 104);
        ui.inset_panel(char_box, pack_color(0.08, 0.08, 0.10), 0.95);
        draw_inventory_player_3d(
            ui,
            Rect::new(char_box.x + 26, char_box.y + 4, 72, 96),
            mouse_pos,
            &player.inventory.armor,
            local_skin,
            skin_slim,
        );
        draw_armor_and_offhand_slots(ui.buffer, ui.width, ui.height, start_x + 22, start_y + 36, start_x + 82, start_y + 114, player, hovered_slot);

        ui.text("PLAYER", char_box.x + 110, char_box.y + 16, 1, 1, pack_color(1.0, 0.88, 0.25));
        ui.text("CREATIVE", char_box.x + 110, char_box.y + 38, 1, 1, pack_color(0.4, 0.9, 0.4));
        ui.text("FLYING: ON", char_box.x + 110, char_box.y + 58, 1, 1, pack_color(0.4, 0.8, 1.0));
        ui.text("GODMODE", char_box.x + 110, char_box.y + 78, 1, 1, pack_color(0.9, 0.7, 0.3));

        ui.inset_panel(Rect::new(start_x + 208, start_y + 34, 242, 104), pack_color(0.10, 0.10, 0.12), 0.85);
        ui.text("Crafting 2x2", start_x + 220, start_y + 26, 1, 1, pack_color(0.85, 0.85, 0.85));
        draw_crafting_2x2_slots(
            ui,
            layout.crafting_2x2_grid(46),
            start_x + 310,
            start_y + 74,
            Rect::new(start_x + 350, start_y + 64, 42, 42),
            player,
            recipes,
            hovered_slot,
            None,
        );

        ui.inset_panel(Rect::new(start_x + 14, start_y + 140, 436, 126), pack_color(0.10, 0.10, 0.12), 0.85);
        ui.text("Backpack", start_x + 22, start_y + 132, 1, 1, pack_color(0.75, 0.75, 0.75));
        draw_backpack_slots(ui, layout.main_grid(144), player, hovered_slot);

        ui.inset_panel(Rect::new(start_x + 10, start_y + 270, 444, 52), pack_color(0.10, 0.10, 0.12), 0.85);
        ui.text("Hotbar", start_x + 16, start_y + 264, 1, 1, pack_color(0.85, 0.85, 0.4));
        ui.text("TRASH", start_x + 424, start_y + 264, 1, 1, pack_color(1.0, 0.4, 0.4));
        draw_hotbar_slots(ui, layout.hotbar_grid(276), player, hovered_slot, pack_color(0.4, 0.75, 1.0));
        draw_trash_slot(ui, layout.trash_rect(276), hovered_slot == Some(InventorySlotTarget::Trash));

        let footer = if is_gamepad_active {
            "[A]: ALL | [X]: 1 ITEM/HALF | [Y]: MOVE | [B]: CLOSE"
        } else {
            "LPM: ALL | PPM: 1 ITEM/HALF | SHIFT+LPM: MOVE | [E]/[ESC]: CLOSE"
        };
        ui.text(footer, start_x + 16, start_y + 338, 1, 1, pack_color(0.7, 0.7, 0.75));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_inventory_screen(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
    crafting_table_open: bool,
    recipes: &RecipeBook,
    unlocked_recipe_indices: &[usize],
    recipe_book_open: bool,
    recipe_book_scroll: usize,
    recipe_book_status: Option<&str>,
    creative_search: &str,
    creative_search_focused: bool,
    mouse_pos: Option<(f32, f32)>,
    is_gamepad_active: bool,
) {
    let empty_meta = HashMap::new();
    draw_inventory_screen_with_meta(
        buffer,
        width,
        height,
        player,
        hovered_slot,
        crafting_table_open,
        recipes,
        unlocked_recipe_indices,
        recipe_book_open,
        recipe_book_scroll,
        recipe_book_status,
        creative_search,
        creative_search_focused,
        mouse_pos,
        is_gamepad_active,
        &empty_meta,
        None,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_inventory_screen_with_meta(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
    crafting_table_open: bool,
    recipes: &RecipeBook,
    unlocked_recipe_indices: &[usize],
    recipe_book_open: bool,
    recipe_book_scroll: usize,
    recipe_book_status: Option<&str>,
    creative_search: &str,
    creative_search_focused: bool,
    mouse_pos: Option<(f32, f32)>,
    is_gamepad_active: bool,
    item_metas: &HashMap<u32, ItemMetaEntry>,
    local_skin: Option<&RustcraftSkin>,
    skin_slim: bool,
) {
    draw_inventory_screen_full(
        buffer,
        width,
        height,
        player,
        hovered_slot,
        crafting_table_open,
        recipes,
        unlocked_recipe_indices,
        recipe_book_open,
        recipe_book_scroll,
        recipe_book_status,
        false,
        None,
        creative_search,
        creative_search_focused,
        mouse_pos,
        is_gamepad_active,
        item_metas,
        local_skin,
        skin_slim,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_inventory_screen_full(
    buffer: &mut [u32],
    width: usize,
    height: usize,
    player: &Player,
    hovered_slot: Option<InventorySlotTarget>,
    crafting_table_open: bool,
    recipes: &RecipeBook,
    unlocked_recipe_indices: &[usize],
    recipe_book_open: bool,
    recipe_book_scroll: usize,
    recipe_book_status: Option<&str>,
    recipe_book_filter_craftable: bool,
    recipe_book_ghost: Option<usize>,
    creative_search: &str,
    creative_search_focused: bool,
    mouse_pos: Option<(f32, f32)>,
    is_gamepad_active: bool,
    item_metas: &HashMap<u32, ItemMetaEntry>,
    local_skin: Option<&RustcraftSkin>,
    skin_slim: bool,
) {
    let mut ui = UiCanvas::new(buffer, width, height);
    ui.backdrop(None, pack_color(0.0, 0.0, 0.0), 0.55);

    let layout = InventoryLayout::new(width, height, crafting_table_open);
    let start_x = layout.start_x;
    let start_y = layout.start_y;

    if player.gamemode == GameMode::Creative {
        draw_creative_screen(
            &mut ui,
            &layout,
            player,
            hovered_slot,
            recipes,
            creative_search,
            creative_search_focused,
            mouse_pos,
            is_gamepad_active,
            local_skin,
            skin_slim,
        );
    } else {
        let win_rect = Rect::new(start_x - 8, start_y, 480, 360);
        let (win_x, win_y, win_w, win_h) = (win_rect.x, win_rect.y, win_rect.w, win_rect.h);

        ui.fill_alpha(win_rect, pack_color(0.15, 0.15, 0.18), 0.98);
        ui.bevel_border(win_rect, 3, pack_color(0.38, 0.38, 0.44), pack_color(0.05, 0.05, 0.06));
        ui.fill(Rect::new(win_x + 3, win_y + 3, win_w - 6, 1), pack_color(0.48, 0.48, 0.54));

        ui.fill(Rect::new(win_x + 3, win_y + 3, win_w - 6, 25), pack_color(0.11, 0.11, 0.14));
        ui.fill(Rect::new(win_x + 3, win_y + 27, win_w - 6, 1), pack_color(0.07, 0.07, 0.09));

        let title = if crafting_table_open { "CRAFTING TABLE" } else { "INVENTORY" };
        ui.text(title, win_x + 14, win_y + 7, 2, 1, pack_color(1.0, 0.88, 0.25));
        ui.text("[SURVIVAL]", win_x + win_w - 90, win_y + 9, 1, 1, pack_color(0.45, 0.85, 0.50));

        let surv_footer = if is_gamepad_active {
            "[A]: ALL | [X]: 1 ITEM/HALF | [Y]: QUICK MOVE | [B]: CLOSE"
        } else {
            "LMB: ALL | RMB: 1 ITEM / HALF | [E]/[ESC]/[B]: CLOSE"
        };
        ui.fill(Rect::new(win_x + 3, win_y + win_h - 22, win_w - 6, 19), pack_color(0.11, 0.11, 0.14));
        ui.fill(Rect::new(win_x + 3, win_y + win_h - 22, win_w - 6, 1), pack_color(0.07, 0.07, 0.09));
        ui.text(surv_footer, win_x + 12, win_y + win_h - 16, 1, 1, pack_color(0.70, 0.70, 0.75));

        let ghost_recipe = recipe_book_ghost.and_then(|idx| recipes.recipes().get(idx));
        if crafting_table_open {
            ui.inset_panel(Rect::new(start_x + 14, start_y + 30, 276, 108), pack_color(0.10, 0.10, 0.12), 0.85);
            ui.text("3x3 Grid", start_x + 40, start_y + 20, 1, 1, pack_color(0.8, 0.8, 0.8));
            draw_recipe_book_toggle_button(&mut ui, &layout, recipe_book_open, hovered_slot);

            let craft_3x3 = layout.crafting_3x3_grid();
            for idx in 0..9 {
                let is_hovered = hovered_slot == Some(InventorySlotTarget::Crafting3x3(idx));
                let slot_rect = craft_3x3.slot(idx);
                ui.inventory_slot(slot_rect, player.inventory.crafting_3x3[idx], is_hovered, None);
                if player.inventory.crafting_3x3[idx].is_none() {
                    if let Some(block) = ghost_recipe.and_then(|r| recipe_ingredient_at_slot(r, 3, idx)) {
                        draw_ghost_ingredient(&mut ui, slot_rect, block);
                    }
                }
            }

            ui.text("==>", start_x + 175, start_y + 85, 2, 1, pack_color(0.9, 0.85, 0.3));
            let result_item = recipes.match_grid(&player.inventory.crafting_3x3, 3, 3);
            ui.inventory_slot(
                Rect::new(start_x + 230, start_y + 75, 42, 42),
                result_item,
                hovered_slot == Some(InventorySlotTarget::CraftingOutput),
                None,
            );

            let char_box = Rect::new(start_x + 300, start_y + 30, 150, 108);
            ui.inset_panel(char_box, pack_color(0.08, 0.08, 0.10), 0.95);
            draw_inventory_player_3d(
                &mut ui,
                Rect::new(char_box.x + 22, char_box.y + 4, 54, 100),
                mouse_pos,
                &player.inventory.armor,
                local_skin,
                skin_slim,
            );
            draw_armor_and_offhand_slots(ui.buffer, ui.width, ui.height, start_x + 300, start_y + 34, start_x + 360, start_y + 112, player, hovered_slot);
            draw_player_vitals_panel(&mut ui, char_box.x + 75, char_box.y, 68, player);

            if recipe_book_open {
                draw_recipe_book_overlay(
                    &mut ui,
                    &layout,
                    player,
                    recipes,
                    unlocked_recipe_indices,
                    recipe_book_scroll,
                    recipe_book_status,
                    recipe_book_filter_craftable,
                    hovered_slot,
                );
            }
        } else {
            let char_box = Rect::new(start_x + 14, start_y + 32, 186, 106);
            ui.inset_panel(char_box, pack_color(0.08, 0.08, 0.10), 0.95);
            draw_inventory_player_3d(
                &mut ui,
                Rect::new(char_box.x + 28, char_box.y + 4, 72, 98),
                mouse_pos,
                &player.inventory.armor,
                local_skin,
                skin_slim,
            );
            draw_armor_and_offhand_slots(ui.buffer, ui.width, ui.height, start_x + 18, start_y + 34, start_x + 78, start_y + 112, player, hovered_slot);
            draw_player_vitals_panel(&mut ui, char_box.x + 106, char_box.y, 72, player);

            let craft_box = Rect::new(start_x + 208, start_y + 32, 242, 106);
            ui.inset_panel(craft_box, pack_color(0.10, 0.10, 0.12), 0.85);
            ui.text("CRAFTING (2x2)", craft_box.x + 12, craft_box.y + 8, 1, 1, pack_color(0.85, 0.85, 0.85));
            draw_recipe_book_toggle_button(&mut ui, &layout, recipe_book_open, hovered_slot);
            draw_crafting_2x2_slots(
                &mut ui,
                layout.crafting_2x2_grid(48),
                start_x + 310,
                start_y + 78,
                Rect::new(start_x + 350, start_y + 68, 42, 42),
                player,
                recipes,
                hovered_slot,
                ghost_recipe,
            );

            if recipe_book_open {
                draw_recipe_book_overlay(
                    &mut ui,
                    &layout,
                    player,
                    recipes,
                    unlocked_recipe_indices,
                    recipe_book_scroll,
                    recipe_book_status,
                    recipe_book_filter_craftable,
                    hovered_slot,
                );
            }
        }

        ui.inset_panel(Rect::new(start_x + 14, start_y + 144, 436, 134), pack_color(0.10, 0.10, 0.12), 0.85);
        ui.text("BACKPACK", start_x + 22, start_y + 146, 1, 1, pack_color(0.75, 0.75, 0.80));
        draw_backpack_slots(&mut ui, layout.main_grid(160), player, hovered_slot);

        ui.inset_panel(Rect::new(start_x + 10, start_y + 282, 444, 52), pack_color(0.10, 0.10, 0.12), 0.85);
        ui.text("QUICK ACCESS HOTBAR", start_x + 16, start_y + 284, 1, 1, pack_color(0.85, 0.85, 0.40));
        draw_hotbar_slots(&mut ui, layout.hotbar_grid(295), player, hovered_slot, pack_color(0.4, 0.7, 1.0));
    }

    if !item_metas.is_empty() {
        let hotbar_y = if player.gamemode == GameMode::Creative {
            if player.creative_tab < CREATIVE_TABS.len() - 1 {
                242
            } else {
                276
            }
        } else {
            295
        };
        let hb_grid = layout.hotbar_grid(hotbar_y);
        for i in 0..10 {
            if let Some(st) = player.inventory.hotbar[i] {
                if st.meta_id != 0 {
                    if let Some(meta) = item_metas.get(&st.meta_id) {
                        if meta.glint {
                            ui.draw_glint_accent(hb_grid.slot(i), meta.color);
                        }
                    }
                }
            }
        }
        let show_main_grid =
            player.gamemode != GameMode::Creative || player.creative_tab >= CREATIVE_TABS.len() - 1;
        if show_main_grid {
            let main_y = if player.gamemode == GameMode::Creative { 144 } else { 160 };
            let m_grid = layout.main_grid(main_y);
            for i in 0..27 {
                if let Some(st) = player.inventory.main[i] {
                    if st.meta_id != 0 {
                        if let Some(meta) = item_metas.get(&st.meta_id) {
                            if meta.glint {
                                ui.draw_glint_accent(m_grid.slot(i), meta.color);
                            }
                        }
                    }
                }
            }
        }
    }

    enum HoveredTip {
        Stack(ItemStack),
        Plain(String, u8),
    }

    let hovered_tip = hovered_slot.and_then(|target| match target {
        InventorySlotTarget::Hotbar(i) => player.inventory.hotbar[i].map(HoveredTip::Stack),
        InventorySlotTarget::Main(i) => player.inventory.main[i].map(HoveredTip::Stack),
        InventorySlotTarget::Crafting2x2(i) => player.inventory.crafting_2x2[i].map(HoveredTip::Stack),
        InventorySlotTarget::Crafting3x3(i) => player.inventory.crafting_3x3[i].map(HoveredTip::Stack),
        InventorySlotTarget::Armor(i) => player.inventory.armor[i].map(HoveredTip::Stack),
        InventorySlotTarget::Offhand => player.inventory.offhand.map(HoveredTip::Stack),
        InventorySlotTarget::CraftingOutput => {
            let res = if crafting_table_open {
                recipes.match_grid(&player.inventory.crafting_3x3, 3, 3)
            } else {
                recipes.match_grid(&player.inventory.crafting_2x2, 2, 2)
            };
            res.map(HoveredTip::Stack)
        }
        InventorySlotTarget::Creative(id) => Some(HoveredTip::Plain(BlockId::from_u8(id).display_name().to_string(), 64)),
        InventorySlotTarget::CreativeTab(idx) => (idx < CREATIVE_TABS.len()).then(|| HoveredTip::Plain(format!("Category: {}", creative_tab_label(idx)), 1)),
        InventorySlotTarget::CreativeSearchBox => Some(HoveredTip::Plain("Click to search blocks & items".to_string(), 1)),
        InventorySlotTarget::CreativeSearchClear => Some(HoveredTip::Plain("Clear search".to_string(), 1)),
        InventorySlotTarget::CreativeScrollUp => Some(HoveredTip::Plain("Scroll Up (Mouse Wheel Up)".to_string(), 1)),
        InventorySlotTarget::CreativeScrollDown => Some(HoveredTip::Plain("Scroll Down (Mouse Wheel Down)".to_string(), 1)),
        InventorySlotTarget::RecipeBookToggle => Some(HoveredTip::Plain("Toggle recipe book".to_string(), 1)),
        InventorySlotTarget::RecipeBookFilterToggle => Some(HoveredTip::Plain("Filter craftable recipes".to_string(), 1)),
        InventorySlotTarget::RecipeEntry(index) => recipes.recipes().get(index).map(|r| HoveredTip::Plain(r.result.block.display_name().to_string(), r.result.count)),
        InventorySlotTarget::Trash => {
            let tip = if is_gamepad_active {
                "TRASH ([A]: Delete held item | [X]: Clear hotbar)"
            } else {
                "TRASH (LMB: Delete held item | Shift+LMB: Clear hotbar)"
            };
            Some(HoveredTip::Plain(tip.to_string(), 1))
        }
    });

    match hovered_tip {
        Some(HoveredTip::Stack(stack)) => {
            let custom_meta = (stack.meta_id != 0).then(|| item_metas.get(&stack.meta_id)).flatten();
            if let Some(meta) = custom_meta {
                let mut lines: Vec<(String, u32)> = Vec::new();
                let title_base = if meta.name.is_empty() {
                    stack.block.display_name()
                } else {
                    meta.name.as_str()
                };
                let title = if stack.count > 1 {
                    format!("{} (x{})", title_base, stack.count)
                } else {
                    title_base.to_string()
                };
                let name_color = meta.color.map_or_else(
                    || pack_color(1.0, 0.88, 0.35),
                    |c| pack_color(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0),
                );
                lines.push((title, name_color));
                for l in &meta.lore {
                    lines.push((l.clone(), pack_color(0.76, 0.78, 0.86)));
                }
                if meta.unbreakable {
                    lines.push(("Unbreakable".to_string(), pack_color(0.45, 0.72, 1.0)));
                }
                ui.tooltip_lines(&lines, mouse_pos);
            } else {
                let name = stack.block.display_name();
                let text = if stack.count > 1 {
                    format!("{} (x{})", name.to_uppercase(), stack.count)
                } else {
                    name.to_uppercase()
                };
                ui.tooltip(&text, mouse_pos, pack_color(1.0, 0.95, 0.4));
            }
        }
        Some(HoveredTip::Plain(name, count)) => {
            let text = if count > 1 { format!("{} (x{})", name.to_uppercase(), count) } else { name.to_uppercase() };
            ui.tooltip(&text, mouse_pos, pack_color(1.0, 0.95, 0.4));
        }
        None => {}
    }

    if let Some(held) = player.inventory.held_item {
        if let Some((mx, my)) = mouse_pos {
            let hx = mx as i32 - 14;
            let hy = my as i32 - 14;
            draw_item_icon(ui.buffer, ui.width, ui.height, held.block, hx, hy, 28);
            if held.count > 1 {
                let count_str = format!("{}", held.count);
                ui.text(&count_str, hx + 14, hy + 14, 1, 1, pack_color(1.0, 1.0, 1.0));
            }
        }
    }

    if let Some((mx, my)) = mouse_pos {
        draw_cursor_pointer(ui.buffer, ui.width, ui.height, mx as i32, my as i32);
    }
}
