//! Player state domain facade (`Player`, `Camera`, `Inventory`, `ItemStack`, `Trading`, `Achievements`, `Quests`, `Recipes`).
//! Strictly isolated from platform-specific `#[cfg]` code.

pub mod achievements;
pub mod camera;
pub mod death_cause;
pub mod inventory;
pub mod quests;
pub mod recipes;
pub mod skin;
pub mod skin_png;
pub mod state;
pub mod trading;

#[cfg(test)]
mod skin_tests;
#[cfg(test)]
mod tests_state;

pub use achievements::{AchievementId, AchievementProgress};
pub use camera::Camera;
pub use death_cause::DeathCause;
pub use inventory::{
    gather_matching_into_held, DoubleClickTracker, DragKind, Inventory, ItemStack, SlotDragState,
    DOUBLE_CLICK_WINDOW_SECS,
};
pub use quests::{
    quests_in_category, QuestCategory, QuestDef, QuestObjective, QuestProgress, QUESTS,
    QUEST_COUNT,
};
pub use recipes::{Recipe, RecipeBook};
pub use skin::{
    RustcraftSkin, SkinError, SkinModelVariant, MAX_SKIN_PNG_BYTES, MAX_SKIN_WIRE_BYTES,
    SKIN_HEIGHT, SKIN_RGBA_LEN, SKIN_WIDTH,
};
pub use skin_png::import_minecraft_skin_png;
pub use state::{GameMode, Player, SavedPlayerData};
pub use trading::{
    consume_item_from_player, count_item_in_player, TradeOffer, VillagerProfession,
};
