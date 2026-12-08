//! Fasada minimapy, pełnoekranowej mapy świata oraz systemu znaczników (waypoints).
//! Całkowicie wolna od atrybutów `#[cfg]`.

mod radar;
mod storage;
#[cfg(test)]
mod tests;
mod tiles;
mod types;
mod waypoints_ui;
mod worldmap;

pub use radar::{draw_clipped_rect_outline, draw_minimap, draw_minimap_with_tiles};
pub use storage::{
    fast_calculate_map_color, load_waypoints, parse_waypoints_str, sample_chunk_column,
    sample_chunk_column_y, sample_surface, save_waypoints, serialize_waypoints,
};
pub use tiles::{
    compress_tile_rgb, decompress_tile_rgb, extract_chunk_surface, pyramid_zoom_for_scale,
    render_tile_from_surfaces, render_tile_with_procedural_fallback,
    sample_procedural_surface_color, ChunkSurfaceSlice, TileData, TileKey, WorldMapTileCache,
    MAX_CACHED_TILES, MAX_TILE_ZOOM_OUT, TILE_PIXELS, TILE_RGB_BYTES, TILE_SIZE, UNEXPLORED_PIXEL,
};
pub use types::{
    MinimapMode, MinimapState, WAYPOINT_COLORS, Waypoint, WorldMapContextMenu, WorldMapState,
};
pub use waypoints_ui::{
    draw_waypoint_manager, draw_world_waypoint_markers, waypoint_dialog_buttons,
    waypoint_manager_buttons, waypoint_row_buttons, worldmap_context_menu_rects,
    worldmap_top_bar_buttons,
};
pub use worldmap::{draw_worldmap, visible_worldmap_tiles};
