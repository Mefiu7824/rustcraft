# RustCraft Scripting Guide (Lua 5.4)

RustCraft ships with a built-in, zero-dependency **Lua 5.4** server-side scripting runtime embedded directly inside `ServerCore`. The exact same scripts work identically in **Multiplayer Dedicated Server** and **Singleplayer** (`LocalServerSession`) across Linux, Windows, macOS, PS Vita, Android, and WebAssembly.

---

## 1. Package Layouts

### Dedicated Server Plugins (`plugins/<id>/`)
```text
plugins/my_plugin/
├── plugin.json
├── init.lua            # default entry (configurable via "entry")
├── helpers.lua         # loaded via require("helpers")
└── schematics/         # optional .rcschem files
```

Example `plugin.json`:
```json
{
  "id": "my_plugin",
  "name": "My Plugin",
  "version": "1.0.0",
  "author": "You",
  "description": "Custom server commands and events",
  "entry": "init.lua",
  "limits": {
    "max_instructions_per_event": 100000,
    "max_memory_mb": 4,
    "max_consecutive_faults": 10
  }
}
```

### Gamemode Packs (`gamemodes/<id>/`)
```text
gamemodes/parkour/
├── gamemode.json
├── scripts/
│   └── init.lua
└── schematics/
```
`gamemode.json` uses the same schema as `plugin.json` (default limits: `250000` instructions/event, `16 MB` memory).

### Singleplayer Adventure Maps (`saves/slot_<N>/`)
Singleplayer worlds automatically load scripts from the save slot directory **before** the local player joins, and flush `store.*` automatically when saving the world:
- `saves/slot_<N>/gamemode.json` (full gamemode pack), **or**
- `saves/slot_<N>/scripts/main.lua` / `scripts/init.lua` (standalone map script loaded as `map_script`),
- plus any optional `saves/slot_<N>/plugins/*`,
- plus `saves/slot_<N>/schematics/` for `.rcschem` files,
- persistent data is stored atomically in `saves/slot_<N>/script_data/<id>.json`.

---

## 2. Official Reference Gamemodes

Four working reference gamemodes are included in `gamemodes/`, each backed by an automated headless integration test in `tests/scripting/`:

| Gamemode | Directory | Showcases |
|---|---|---|
| **Parkour** | `gamemodes/parkour` | Regions (`define_box`), `player.move_block` jump pads & fall reset, holograms, sidebar, persistent `best_time`, `/cp`, `/parkour` |
| **SkyBlock** | `gamemodes/skyblock` | Void multi-world (`worlds.create`), `save_schematic` / `paste_schematic` with markers, `set_chest_slot`, island build protection, Grid GUI shop (`/is`, `/is shop`, `/is reset`) |
| **BedWars Mini** | `gamemodes/bedwars_mini` | In-memory template cloning (`worlds.clone_template`), teams (`friendly_fire = false`), bed destruction rules, NPC shopkeepers, resource generators, full world cleanup (`worlds.destroy`) |
| **Story Demo** | `gamemodes/story_demo` | Humanoid NPC (`Archmage Valen`), coroutine dialog branching (`ui.open_dialog` + `task.wait_dialog`), lightning + gate opening, boss fight + BossBar, persistent quest flags |

Run any reference test directly from the CLI:
```bash
cargo run --bin rustcraft-server -- \
  --test-script tests/scripting/parkour_test.lua \
  --gamemode-dir gamemodes/parkour
```

---

## 3. Core API Modules

All modules are exposed as globals and also under `rc.<module>`:

- **`server`** — `log(level, msg)`, `broadcast(msg)`, `execute(cmd)`, `tick()`, `sim_time()`, `get_time()`, `set_time(t)`, `get_weather()`, `set_weather(kind)`, `get_spawn()`, `set_spawn(pos)`.
- **`events`** — `on(name, fn, opts?)`, `once(name, fn, opts?)`, `off(id)`, `emit(custom_name, payload)`.
  - Options: `{ priority = "lowest"|"low"|"normal"|"high"|"highest"|"monitor", ignore_cancelled = true }`.
  - Built-in events: `player.join`, `player.quit`, `player.chat`, `player.command`, `player.move_block`, `player.region_enter`, `player.region_leave`, `player.damage`, `player.death`, `player.respawn`, `block.break`, `block.place`, `block.interact`, `entity.spawn`, `entity.interact`, `entity.damage`, `entity.death`, `item.use`, `ui.modal_click`, `ui.modal_close`, `server.tick`.
- **`commands`** — `register(name, { aliases?, permission?, usage?, description?, player_only?, handler = function(ctx) ... end })`, `unregister(name)`.
  - `ctx` provides `sender_name`, `sender_id`, `player`, `command`, `args`, `permission_level`.
- **`task`** — `after(secs, fn)`, `every(secs, fn)`, `after_ticks(ticks, fn)`, `cancel(id)`, `spawn(fn)`, `wait(secs)`, `wait_ticks(n)`, `wait_event(name, timeout?)`, `wait_dialog(player, modal_id, timeout?)`.
- **`players`** — `all()`, `get(id)`, `by_name(name)`, `count()`.
  - `PlayerHandle` fields: `id`, `name`, `x`, `y`, `z`, `dimension`, `world_id`, `world`, `health`, `max_health`, `hunger`, `gamemode`.
  - Methods: `:send_message(text)`, `:teleport(pos, world?)`, `:set_gamemode(gm)`, `:heal(hp?)`, `:damage(amount)`, `:give(item, count?)`, `:take(item, count?)`, `:count_item(item)`, `:clear_inventory()`, `:set_fly(bool)`, `:set_god(bool)`, `:kick(reason?)`, `:get_temp(key)`, `:set_temp(key, val)`, `:set_team(team_id?)`, `:set_velocity(vx, vy, vz)`, `:send_title(title, subtitle, fade_in, stay, fade_out)`, `:send_actionbar(text, duration)`, `:play_sound(name, vol?, pitch?)`.
- **`worlds`** — `main()`, `rether()`, `create(name, { generator = "void"|"superflat"|"default", env = "overworld"|"rether" })`, `clone_template(template, instance)`, `get(name)`, `destroy(name)`, `list()`.
  - `WorldHandle` methods: `:get_block(pos)`, `:set_block(pos, block)`, `:fill(min, max, block)`, `:replace(min, max, from, to)`, `:set_rule(key, val)`, `:get_rule(key)`, `:set_time(t)`, `:lock_time(bool)`, `:save_schematic(name, min, max, markers?)`, `:paste_schematic(name, origin, opts?)`, `:snapshot(min, max)`, `:restore_snapshot(snap)`, `:set_chest_slot(pos, slot, item_or_nil)`, `:clear_chest(pos)`, `:strike_lightning(pos)`, `:explode(pos, radius?)`, `:raycast(origin, dir, max_dist?)`, `:spawn_particles(kind, x, y, z, count?, spread?, rgb?)`, `:play_sound(name, x, y, z, vol?, pitch?)`.
- **`ui`** — `send_title(...)`, `send_actionbar(...)`, `sidebar_set(player, title, lines)`, `sidebar_clear(player)`, `bossbar_show(player, bar_id, title, progress?, rgb?)`, `bossbar_update(bar_id, progress?, title?, rgb?)`, `bossbar_hide(bar_id)`, `open_grid(player, modal_id, title, rows?, items?)`, `open_dialog(player, modal_id, speaker, text, choices, portrait_skin?)`, `close_modal(player, modal_id?)`.
- **`teams`** — `create(id, { prefix?, color?, friendly_fire? })`, `delete(id)`, `add(id, player)`, `remove(id, player)`, `members(id)`, `get(id)`.
- **`items`** — `create({ block, count?, durability?, name?, lore?, tag?, glint?, unbreakable?, color? })` returns an item spec with a replicated `meta_id` usable with `player:give(...)`, `player:count_item(...)`, `ui.open_grid(...)`, and `world:set_chest_slot(...)`.
- **`regions`** — `define_box(id, world, min, max, flags?)`, `define_sphere(id, world, center, radius, flags?)`, `remove(id)`, `at(world, pos)`, `players_in(id)`.
- **`entities`** — `spawn_mob(world, kind, pos, opts?)`, `spawn_item(world, pos, block, count?)`, `clear_mobs(world, kind?)`, `count_mobs(world)`, `get(id)`, `by_tag(tag)`, `spawn_hologram(world, pos, lines)`.
  - `EntityHandle`: `:pos()`, `:teleport(pos)`, `:set_name(name)`, `:has_tag(tag)`, `:add_tag(tag)`, `:remove_tag(tag)`, `:health()`, `:set_health(hp)`, `:remove()`.
  - `HologramHandle`: `:set_lines(lines)`, `:move(pos)`, `:remove()`.
- **`store`** — `store.global`, `store.player(player_or_name)`, `store.world(world_or_name)` each expose `:get(key)`, `:set(key, val)`, `:delete(key)`.

---

## 4. Sandbox, Hot-Reload, and Profiling

Every plugin runs in its own isolated Lua VM without `io`, `os`, `debug`, `package`, `dofile`, or `loadfile`. `require("mod.name")` only resolves `.lua` files inside the same package directory.

- **Watchdog**: Infinite loops (`while true do end`) abort immediately on instruction fuel exhaustion without freezing the server tick loop. Repeated faults auto-disable the offending plugin.
- **Resource Ownership**: Every event listener, command, timer, coroutine, region, team, hologram, and spawned NPC is tagged with `OwnerId`. Running `/script reload <id>` deterministically cleans up all resources owned by that plugin before reloading from disk.

### Admin Commands (`/script`)
- `/script list` — list loaded plugins/gamemodes and their status (`Active`, `Disabled`, `Faulted`).
- `/script info <id>` — inspect manifest metadata, limits, fault count, and registered resources.
- `/script reload [id]` — hot-reload one plugin or all loaded scripts.
- `/script enable <id>` / `/script disable <id>` — toggle a plugin live.
- `/script profile [reset|<seconds>]` — view per-`(plugin, hook)` call counts, average/max/total execution time in microseconds, reset counters, or capture a timed window (`1..300` seconds).
- `/script types [path]` — write fresh LuaLS annotations (`types/rustcraft_api.lua` by default).

---

## 5. VS Code Autocomplete (LuaLS) & Headless Testing

### LuaLS Type Definitions
The repository includes `types/rustcraft_api.lua` (`---@meta`). Install the **Lua (sumneko.lua)** extension in VS Code and add `types` to `Lua.workspace.library` (or keep `types/rustcraft_api.lua` in your workspace) for full autocomplete and parameter hints. Regenerate it anytime with:
```bash
cargo run --bin rustcraft-server -- --emit-lua-types types/rustcraft_api.lua
```

### Headless Test Runner (`--test-script`)
Use `rustcraft-server --test-script <file.lua>` to run automated integration tests in an in-memory `ServerCore` (zero graphics, zero disk writes, deterministic 20 TPS ticks):
```bash
cargo run --bin rustcraft-server -- \
  --test-script tests/scripting/bedwars_mini_test.lua \
  --gamemode-dir gamemodes/bedwars_mini
```
Inside `--test-script` mode only, the `test.*` helper module is injected:
- `test.spawn_bot(name, opts?)`, `test.remove_bot(bot)`
- `test.tick(count?)`
- `test.command(bot_or_nil, line)`, `test.chat(bot, text)`
- `test.move_bot(bot, pos)`, `test.break_block(bot, pos)`, `test.place_block(bot, pos, block)`
- `test.interact_mob(bot, entity)`, `test.click_modal(bot, index, button?)`, `test.close_modal(bot)`, `test.use_item(bot, target_block?)`
- `test.drain_messages(bot)`
- `test.assert(cond, msg?)`, `test.assert_eq(actual, expected, msg?)`
