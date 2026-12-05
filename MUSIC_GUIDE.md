# RustCraft Music & Playlist Guide

RustCraft supports custom background music and **JSON-driven playlist rules** without modifying any Rust code. You can drop plain `.opus`, `.ogg`, or `.wav` files into the `soundtracks/` folder and control when they play via `soundtracks/playlist.json`.

---

## 1. Where the `soundtracks/` Folder Lives

| Platform | Location | Notes |
| --- | --- | --- |
| **Linux / Windows / macOS** | `./soundtracks/` next to the executable (or project root) | Bundled tracks and the default `playlist.json` are embedded in standalone binaries; placing files in `./soundtracks/` adds or overrides them. |
| **Android** | `<app external files>/soundtracks/` | Bundled assets are copied/read from app storage; custom tracks can be placed in the app's `soundtracks/` directory. |
| **Sony PS Vita** | `ux0:data/RustCraft/soundtracks/` (with fallback to `app0:soundtracks/`) | Keep tracks in Ogg Opus for low memory usage. |
| **Web / WASM** | `web/soundtracks/` (generated from `soundtracks/` by `./scripts/build_web.sh`) | `web/music.js` fetches `web_index.json` and `playlist.json` (must be strict JSON without `//` comments for browser `JSON.parse`). |

---

## 2. Quick Start: Adding or Reordering Music

1. Drop `.opus`, `.ogg`, or `.wav` files anywhere inside `soundtracks/` (e.g. `soundtracks/uncategorized/my_theme.opus` or `soundtracks/custom/desert_wind.ogg`).
2. Edit `soundtracks/playlist.json` (or copy `soundtracks/playlist.example.json` to `soundtracks/playlist.json`).
3. Restart the game. No recompilation is required.

---

## 3. `playlist.json` Schema (`version: 1`)

```json
{
  "version": 1,
  "default_gap_seconds": [12.0, 35.0],
  "rules": [
    {
      "id": "forests",
      "priority": 15,
      "trigger": {
        "type": "biome",
        "biomes": ["Forest", "BirchForest", "DarkForest"]
      },
      "tracks": [
        "uncategorized/Warm Analog Drift.opus",
        { "file": "uncategorized/Modular Warmth.opus", "weight": 2.0 }
      ],
      "gap_seconds": [10.0, 25.0]
    },
    {
      "id": "fallback",
      "priority": 0,
      "trigger": { "type": "any" },
      "tracks": ["*"]
    }
  ]
}
```

### Fields

- **`version`** *(integer, required)*: Must be `1`.
- **`default_gap_seconds`** *(optional `[min, max]`)*: Default silence interval in seconds between tracks.
- **`rules`** *(array, required)*: Ordered by **`priority` descending** (higher number wins; ties keep declaration order).
  - **`id`** *(string)*: Identifier used in log messages.
  - **`priority`** *(integer, default `0`)*: Highest-priority matching rule with at least one existing track is chosen.
  - **`trigger`** *(object)*:
    - `{ "type": "biome", "biomes": [...] }` — Matches when the player is in the Overworld inside one of the listed biomes.
    - `{ "type": "any" }` — Always matches (useful as a low-priority fallback and for main menu / Rether).
    - `{ "type": "event", "event": "..." }` — Reserved forward-compatible trigger type for future game events (`night`, `rain`, `boss`, `rether`, `menu`, …); accepted cleanly without breaking older configs.
  - **`tracks`** *(array)*:
    - Plain string: `"uncategorized/Arctic Silence.opus"` (or just `"Arctic Silence.opus"`, weight `1.0`).
    - Weighted object: `{ "file": "Arctic Silence.opus", "weight": 2.5 }`.
    - Wildcard `"*"`: Expands to every discovered playable track in `soundtracks/`.
  - **`gap_seconds`** *(optional `[min, max]`)*: Overrides `default_gap_seconds` after a track from this rule plays.

### Runtime Playback Behavior

- **No abrupt cuts:** Crossing into a new biome never cuts off the currently playing track. The new biome's rule takes effect at the next track boundary.
- **No immediate repeats:** When a matching rule has more than one playable track, the track that just finished is excluded from the next draw.
- **Weighted selection:** A track with `"weight": 3.0` is three times as likely to be chosen as one with `"weight": 1.0`.
- **Safe fallback:** Missing `playlist.json`, malformed JSON, unknown biomes, or missing track files **never crash the game** — RustCraft logs a warning (`[SOUNDTRACK]`), skips invalid entries, and falls back to the next matching rule or the built-in shuffle behavior.

---

## 4. Accepted Biome Names

Biome names correspond to the `Biome` enum in `src/features/world/biome.rs` and are parsed **case-insensitively** (ignoring spaces, underscores, and hyphens — so `"BirchForest"`, `"birch_forest"`, and `"Birch Forest"` all match):

- **Cold & Snowy:** `SnowyTaiga`, `SnowyTundra`, `IceSpikes`, `FrozenPeaks`, `SnowySlopes`, `FrozenRiver`, `ColdBeach`
- **Forests & Jungles:** `Forest`, `BirchForest`, `DarkForest`, `AutumnForest`, `CherryGrove`, `FlowerForest`, `Taiga`, `MegaTaiga`, `Jungle`, `JungleEdge`
- **Plains & Wetlands:** `Plains`, `SunflowerPlains`, `Meadow`, `Swamp`, `MushroomIsland`
- **Arid & Warm:** `Desert`, `Badlands`, `Savanna`, `SavannaPlateau`, `Mesa`, `MesaPlateau`, `MesaPlateauForest`, `MesaBryce`
- **Highlands:** `Mountain`, `JaggedPeaks`
- **Water & Coasts:** `Ocean`, `DeepOcean`, `River`, `Beach`, `StoneBeach`

---

## 5. Troubleshooting

- **My custom track never plays:** Check the log for `[SOUNDTRACK]` warnings. Ensure the filename matches the relative path under `soundtracks/` (or exact filename) and uses `.opus`, `.ogg`, or `.wav`.
- **My `playlist.json` was ignored:** Check for a syntax error (e.g. trailing comma). On desktop/console, `//` full-line comments are allowed; on Web/WASM, use strict JSON without comments.
- **Music didn't switch immediately when I walked into a Desert:** This is intentional — the current track finishes naturally, and the Desert rule selects the next track.
