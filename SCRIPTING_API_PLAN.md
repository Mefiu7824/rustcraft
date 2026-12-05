# Plan Architektury: Natywne Server-Side Scripting & Gamemode API (RustCraft)

> **Cel dokumentu:** Zaprojektowanie kompletnego, natywnego, serwerowego API skryptowego dla RustCraft (łączącego model zdarzeniowo-komendowy **Spigot/Paper** z elastycznością i korutynami **Source Lua / Garry's Mod**), pozwalającego tworzyć pełne tryby gry (**SkyBlock, BedWars, Parkour, RPG/Fabuły, Minigry**) oraz pluginy administracyjne **bez rekompilowania silnika i bez modowania klienta**.

---

## Spis Treści
1. [Diagnoza obecnego stanu (`features::modding` vs potrzeby)](#1-diagnoza-obecnego-stanu)
2. [Założenia architektoniczne i wymagania RustCraft](#2-założenia-architektoniczne-i-wymagania-rustcraft)
3. [Wybór silnika skryptowego (VM) i warstwy abstrakcji](#3-wybór-silnika-skryptowego-vm-i-warstwy-abstrakcji)
4. [Architektura 5-warstwowa i rozwiązanie problemu Re-entrancy w Rust](#4-architektura-5-warstwowa-i-rozwiązanie-re-entrancy)
5. [Natywny Event Bus (model Spigot + Source Hooks)](#5-natywny-event-bus)
6. [Pełne API domenowe (Świat, Gracz, Encje, Regiony, Harmonogram, Korutyny, Zapis)](#6-pełne-api-domenowe)
7. [Brakujące fundamenty silnika i rozszerzenia protokołu sieciowego (`v10 → v11`)](#7-brakujące-fundamenty-silnika-i-protokół-v11)
8. [Struktura paczek: `plugins/` oraz `gamemodes/` (+ Singleplayer Story Maps)](#8-struktura-paczek-plugins-i-gamemodes)
9. [Bezpieczeństwo, Sandbox, Watchdog CPU/RAM i Hot-Reload](#9-bezpieczeństwo-sandbox-watchdog-i-hot-reload)
10. [Dowód poprawności projektu: przykłady w Lua (SkyBlock, BedWars, Parkour, Fabuła)](#10-przykłady-praktyczne-w-lua)
11. [Mapa docelowa plików `src/` (zgodna z `AGENTS.md`)](#11-mapa-docelowa-plików)
12. [Plan wdrożenia fazami (Roadmap F0–F6) i analiza ryzyk](#12-plan-wdrożenia-fazami-i-ryzyka)

---

## 1. Diagnoza obecnego stanu

Obecny system modów w `src/features/modding/` (opisany w `MODDING_GUIDE.md`) jest **statycznym systemem definicji danych (JSON Content Pack)**, a nie silnikiem skryptowym:

| Obszar | Stan obecny (`src/features/modding/`) | Dlaczego to za mało dla trybów gry |
|---|---|---|
| **Logika / Skrypty** | Brak. Wyłącznie deklaratywna lista `ModAction` (7 akcji: `Message`, `Give`, `Heal`, `FlyToggle`, `Time`, `SpawnMob`, `ClearInventory`). | Brak zmiennych, warunków, pętli, stanów gry, timerów i logiki warunkowej. |
| **Integracja z `ServerCore`** | `execute_mod_command()` operuje na klientowym `CommandContext`; `ServerCore::execute_command()` w ogóle nie wywołuje komend modów. | Dedykowany serwer (`rustcraft-server`) nie ma żadnej kontroli skryptowej nad rozgrywką. |
| **Zdarzenia (Events)** | Brak. Nie można przechwycić ani anulować zniszczenia bloku, ataku, czatu, kliknięcia NPC czy wejścia na blok. | Niemożliwe jest np. chronienie wysp SkyBlock, wykrywanie zniszczenia łóżka w BedWars czy checkpointów Parkour. |
| **Światy i Instancje** | Sztywne `DimensionId::{Overworld, Rether}`, generatory tylko `Default` i `Superflat`, brak schematów i rollbacku. | Brak świata typu `Void`, brak instancjonowania i szybkiego resetowania aren bez restartu serwera. |
| **UI / Prezentacja (Server-Driven)** | Tylko wiadomości tekstowe `ServerPacket::ChatMessage`. | Brak Scoreboardu (sidebar), Title/Subtitle, ActionBar, BossBar, otwieranych GUI (sklep BedWars, dialogi RPG) i hologramów 3D. |
| **Przedmioty i Encje** | `ItemStack` to surowa struktura `(block, count, durability)` bez tagów/nazw; moby mają sztywne vanilla AI. | Nie można stworzyć niestandardowych przedmiotów funkcyjnych (np. Fireball, Różdżka powrotu) ani nieruchomych NPC ze skinami. |
| **Tryby gracza** | `gamemode` to wyłącznie `0` (Survival) i `1` (Creative). | Brak `Adventure` (zakaz kopania przy możliwości interakcji — Parkour/Fabuły) i `Spectator` (eliminacje BedWars). |

**Wniosek:** Obecny `features::modding` należy **zachować jako warstwę definicji zasobów (Content Layer)** (customowe bloki `186..=249`, itemy, tekstury proceduralne i synchronizacja `ModSync`), a obok niego zbudować właściwą **warstwę logiki i orkiestracji (`features::scripting` + `features::server::api`)**.

---

## 2. Założenia architektoniczne i wymagania RustCraft

Projekt musi respektować twarde ograniczenia z `AGENTS.md` oraz `Cargo.toml`:

1. **100% Server-Side & Vanilla Client Friendly:**
   - Logika trybu wykonuje się wyłącznie po stronie `ServerCore`.
   - Klient nie pobiera ani nie uruchamia obcego kodu — dostaje wyłącznie standardowe pakiety stanu (chunki, encje, HUD, GUI, dźwięki, cząsteczki) oraz opcjonalnie deklaratywne tekstury przez `ModSync`.
2. **Współdzielone między Multiplayer i Singleplayer:**
   - `ServerCore` napędza zarówno `rustcraft-server` (TCP), `EmbeddedServer` (LAN), jak i `LocalServerSession` (Singleplayer).
   - Podpięcie skryptów bezpośrednio do `ServerCore` oznacza, że **mapy fabularne, parkoury i lokalny SkyBlock działają w Singleplayerze bez żadnego dodatkowego kodu**.
3. **Zero `#[cfg]` w `src/features/` i pełna przenośność:**
   - Priorytetowe targety to Linux, Windows i **PS Vita (`armv7-sony-vita-newlibeabihf`, limit 180 MB RAM, `panic = "abort"`, brak dynamicznych bibliotek `.so`/`.dll`)**, a drugorzędne to Android i **Web/WASM (`wasm32-unknown-unknown`)**.
   - Silnik skryptowy musi działać deterministycznie w czystym Ruście (bez zależności od C-toolchaina w `src/features/`, bez wątków OS wymaganych w WASM i bez `std::time::Instant` w logice ticków).
4. **Bezpieczeństwo 20 TPS i odporność na błędy skryptów:**
   - Nieskończona pętla (`while true do end`), błąd nil-pointera czy wyciek pamięci w skrypcie może zatrzymać tylko dany plugin/skrypt — **nigdy nie zawiesza ani nie panikuje serwera**.
5. **Ergonomia zbliżona do Source Lua + Spigot:**
   - Skrypt ma być czytelny w 20 linijkach kodu, posiadać **korutyny (`task.wait`)** eliminujące "callback hell" w fabułach i maszynach stanów aren, oraz **hot-reload** (`/script reload`) bez wyrzucania graczy.

---

## 3. Wybór silnika skryptowego (VM) i warstwy abstrakcji

### Porównanie kandydatów

| Technologia | Plusy | Minusy w realiach RustCraft | Werdykt |
|---|---|---|---|
| **Lua 5.4 — Pure-Rust VM (`piccolo`)** | 100% czysty Rust (zero C, zero `unsafe` FFI); kompiluje się bezproblemowo na **Linux, Windows, macOS, Android, WASM i PS Vita**; natywny system **fuel/step-budget** (bezpieczne przerywanie nieskończonych pętli); prawdziwe **korutyny** (`coroutine.yield`); dobrze znana składnia (Garry's Mod / Source / Roblox / Factorio). | Wolniejsza od LuaJIT przy ciężkich obliczeniach numerycznych (co nie jest problemem, bo ciężką fizykę/raycasty/schematy robi natywny Rust w `ServerCore`). | **REKOMENDOWANY RDZEŃ** |
| **Lua 5.4 / Luau przez C (`mlua`)** | Bardzo dojrzałe API, opcjonalnie Luau (typizacja, świetny sandbox). | Kompilacja C/C++ na `armv7-sony-vita-newlibeabihf` i `wasm32-unknown-unknown` jest problematyczna i łamie lekki toolchain `Cargo.toml`. | Opcjonalny backend za traitem w `src/platform/` dla dedykowanych serwerów x86_64 w przyszłości |
| **Rhai** | Czysty Rust, proste bindowanie. | Brak korutyn (kluczowych dla fabuł i faz minigier), obca składnia dla społeczności moddingowej MC/Source. | Odrzucony jako główny język |
| **WASM (`wasmi`/`wasmtime`)** | Dowolny język (Rust, Go, C#, TS), wysoka wydajność. | Wymaga kompilacji po stronie twórcy, brak szybkiej edycji pliku tekstowego i instant reload, ciężkie narzędzia dla twórców map. | Możliwy **Tier 2** w przyszłości (za tym samym natywnym API `ServerCore`) |

### Decyzja architektoniczna: Dual-Layer Contract
- **Kontrakt natywny (`ServerApi` w `src/features/server/api/`)** jest w 100% niezależny od Lua — to czysty, typowany interfejs Rust nad `ServerCore`.
- **Domyślny runtime (`src/features/scripting/`)** uruchamia **Lua 5.4 (pure-Rust VM)** ze ścisłym sandboxem, wsparciem korutyn i budżetem instrukcji (`fuel`).
- Dzięki takiemu rozdziałowi:
  - Działa od dnia 1 na **wszystkich platformach** (w tym PS Vita i Web/WASM w Singleplayerze).
  - W przyszłości można dodać alternatywny backend (np. `mlua`/Luau lub WASM dla ogromnych serwerów MMO) bez zmiany ani jednej linii logiki w `ServerCore`.

---

## 4. Architektura 5-warstwowa i rozwiązanie Re-entrancy

```
┌──────────────────────────────────────────────────────────────────────────────┐
│  WARSTWA 5: Pakiety Twórców (plugins/*, gamemodes/*, saves/slot_X/scripts/)  │
│  Lua 5.4 (eventy, komendy, korutyny fabularne, maszyny stanów) + .rcschem   │
└───────────────────────────────────────┬──────────────────────────────────────┘
                                        │ (sandboxed calls + fuel/mem budget)
┌───────────────────────────────────────▼──────────────────────────────────────┐
│  WARSTWA 4: Scripting Runtime (src/features/scripting/)                      │
│  ScriptHost · LuaVM · CoroutineScheduler · ModuleLoader · Profiler · Store  │
└───────────────────────────────────────┬──────────────────────────────────────┘
                                        │ (typed Rust host calls)
┌───────────────────────────────────────▼──────────────────────────────────────┐
│  WARSTWA 3: Native Server API & Event Bus (src/features/server/api/)         │
│  EventBus (priorytety + cancel/mutate) · CommandRegistry · RegionManager     │
│  WorldFacade · PlayerFacade · EntityFacade · UiFacade · SchematicFacade      │
└───────────────────────────────────────┬──────────────────────────────────────┘
                                        │ (mutuje stan + oznacza dirty flags)
┌───────────────────────────────────────▼──────────────────────────────────────┐
│  WARSTWA 2: Autorytatywny ServerCore (src/features/server/)                  │
│  Multi-World ServerWorld · ServerEntities · ReplicationHub · MovementAuth    │
└───────────────────────────────────────┬──────────────────────────────────────┘
                                        │ (ServerOutgoing -> TCP / LocalArc)
┌───────────────────────────────────────▼──────────────────────────────────────┐
│  WARSTWA 1: Protokół v11 + Klient (Server-Driven UI / Render / Audio)        │
│  HUD Overlay · Modal GUI (Grid/Dialog) · Hologramy · Teamy · SFX · Particles │
└──────────────────────────────────────────────────────────────────────────────┘
```

### Kluczowy problem w Ruście: Borrow Checker i Re-entrancy

Podczas gdy `ServerCore` obsługuje zdarzenie (np. `handle_block_change(&mut self, ...)`), musi wywołać skrypt Lua. Skrypt Lua w trakcie obsługi tego zdarzenia może wywołać funkcje mutujące `ServerCore` (np. `player:send_message(...)`, `world:set_block(...)`, `player:teleport(...)`). Gdyby `ScriptHost` żył wewnątrz `ServerCore` i był pożyczony przez `&mut self.scripts`, Rust nie pozwoliłby na jednoczesne przekazanie `&mut ServerCore` do callbacka!

**Rozwiązanie (idiomatyczne, zero `unsafe`, zero `Rc<RefCell>` w `ServerCore`):**
1. `ServerCore` przechowuje pole `pub(crate) scripts: Option<Box<ScriptHost>>` oraz licznik `script_call_depth: u8`.
2. Pomocnicza metoda `ServerCore::with_scripts(|core, host| { ... })` wykonuje O(1) `self.scripts.take()`, przekazuje `(self, &mut host)` do wykonania VM, a na wyjściu (przez RAII drop-guard, odporny na wczesny `return`) odkłada `host` z powrotem do `self.scripts`.
3. **Ochrona przed nieskończoną rekurencją zdarzeń:**
   - Jeśli skrypt w `on_block_change` wywoła `world.set_block(...)`, domyślna flaga `fire_events = false` zapobiega pętli zwrotnej.
   - Nawet przy jawnym `fire_events = true` lub łańcuchu zdarzeń (`PlayerDamage` → `PlayerDeath` → `PlayerRespawn`), licznik `script_call_depth` jest limitowany do `MAX_SCRIPT_DEPTH = 8`; przekroczenie przerywa zagnieżdżone wywołanie i loguje ostrzeżenie.
4. **Spójność replikacji:** Wszystkie zmiany wykonane przez skrypt używają istniejącego `ReplicationHub` (`mark_block_dirty`, `mark_player_dirty`, `emit_teleport`), więc na końcu ticka `flush_replication` wysyła zdeduplikowane pakiety!

---

## 5. Natywny Event Bus

Wzorowany na Spigot (`EventPriority`, `Cancellable`) oraz Source Lua (`hook.Add(eventName, id, fn)`).

### Priorytety i cykl życia zdarzenia
Każdy listener rejestrowany jest z opcjonalnym priorytetem:
1. `Lowest` (pierwszy — np. system ochrony regionów / anty-grief)
2. `Low`
3. `Normal` *(domyślny)*
4. `High`
5. `Highest` (ostateczne nadpisanie decyzji, np. wyjątek dla areny BedWars)
6. `Monitor` (ostatni, **tylko do odczytu** — próba zmiany `event.cancelled` lub pól rzuca błąd; służy do statystyk, logów i achievementów)

Opcja `ignore_cancelled = true` (domyślna dla `Normal`–`Monitor`) automatycznie pomija listener, jeśli wcześniejszy handler anulował zdarzenie.

### Pełny katalog zdarzeń serwera

| Kategoria | Nazwa zdarzenia | Anulowalne? | Mutowalne pola / Dane wejściowe | Punkt wpięcia w `ServerCore` |
|---|---|---|---|---|
| **Lifecycle** | `server.start` / `server.stop` | Nie | `is_dedicated`, `worlds` | `ServerCore::new` / shutdown |
| **Lifecycle** | `server.tick` | Nie | `tick`, `dt`, `sim_time` | `ServerCore::tick` |
| **Gracz** | `player.pre_join` | Tak (`kick_reason`) | `nickname`, `platform`, `kick_reason` | przed `on_player_join` |
| **Gracz** | `player.join` / `player.quit` | Nie | `player`, `join_message` (mut.) | `on_player_join` / `remove_player` |
| **Gracz** | `player.chat` | Tak | `player`, `message` (mut.), `format` (mut.), `recipients` (mut.) | `handle_chat_message` |
| **Gracz** | `player.command` | Tak | `player`, `command`, `args` | `execute_command` |
| **Gracz** | `player.move_block` | Tak (cofa pozycję) | `player`, `from_block`, `to_block`, `world` *(tylko przy zmianie kratki!)* | `validate_player_move` |
| **Gracz** | `player.region_enter` / `region_leave` | Tak (dla `enter`) | `player`, `region_id` | `RegionManager` w `validate_player_move` |
| **Gracz** | `player.sneak` / `player.sprint` | Nie | `player`, `active` | `validate_player_move` |
| **Gracz** | `player.hotbar_select` | Tak | `player`, `prev_slot`, `new_slot` | `handle_select_hotbar_slot` |
| **Gracz** | `player.damage` | Tak | `victim`, `attacker`, `cause`, `damage` (mut.), `knockback` (mut.) | `apply_player_damage` |
| **Gracz** | `player.death` | Nie | `player`, `killer`, `cause`, `keep_inventory` (mut.), `death_message` (mut.), `auto_respawn` (mut.) | `handle_player_death` |
| **Gracz** | `player.respawn` | Nie | `player`, `world` (mut.), `pos` (mut.), `yaw` (mut.) | `handle_player_respawn` |
| **Gracz** | `player.hunger_change` | Tak | `player`, `old_hunger`, `new_hunger` (mut.) | `tick_player_vitals` |
| **Bloki** | `block.break` | Tak | `player`, `world`, `pos`, `block`, `drop_items` (mut.), `drops` (mut.) | `handle_block_change` |
| **Bloki** | `block.place` | Tak | `player`, `world`, `pos`, `block`, `replaced_block` | `handle_block_change` |
| **Bloki** | `block.interact` | Tak | `player`, `world`, `pos`, `block`, `held_item`, `cancel_vanilla` (mut.) | `handle_interact_block` |
| **Bloki** | `block.pressure_plate` | Tak | `world`, `pos`, `entity_or_player`, `pressed` | `sim_pressure_plates.rs` |
| **Bloki** | `block.explode` | Tak | `world`, `origin`, `radius`, `affected_blocks` (mut.), `damage_entities` (mut.) | `simulation.rs` (TNT) |
| **Bloki** | `block.fluid_flow` | Tak | `world`, `from`, `to`, `fluid` *(np. generator bruku SkyBlock!)* | `sim_fluids.rs` |
| **Bloki** | `portal.ignite` / `portal.enter` | Tak | `player`, `world`, `pos` | `portals.rs` |
| **Przedmioty** | `item.use` | Tak | `player`, `item`, `slot`, `target_pos` *(klik PPM z custom itemem)* | `handle_consume_held_item` / nowy `UseItem` |
| **Przedmioty** | `item.drop` / `item.pickup` | Tak | `player`, `item_entity`, `stack` | `handle_drop_item` / `handle_pickup_item` |
| **Przedmioty** | `item.craft` | Tak | `player`, `recipe_result` (mut.) | `handle_craft_recipe` |
| **Kontenery/GUI** | `container.open` / `container.action` | Tak | `player`, `world`, `pos`, `kind` | `handle_interact_block` / `handle_container_action` |
| **Kontenery/GUI** | `ui.modal_click` / `ui.modal_close` | Nie | `player`, `modal_id`, `slot_or_choice`, `button` | nowy `ClientPacket::ScriptModalAction` |
| **Encje/Moby** | `entity.spawn` | Tak | `world`, `entity_id`, `kind`, `pos`, `reason` (natural/script/egg) | `ServerEntities::spawn_mob` |
| **Encje/Moby** | `entity.interact` | Tak | `player`, `entity_id`, `kind`, `tags` *(kluczowe dla NPC!)* | `handle_interact_mob` |
| **Encje/Moby** | `entity.damage` | Tak | `entity_id`, `attacker`, `damage` (mut.) | `handle_attack_mob` |
| **Encje/Moby** | `entity.death` | Nie | `entity_id`, `killer`, `pos`, `drops` (mut.) | `entities.rs` |
| **Pociski** | `projectile.shoot` / `projectile.hit` | Tak | `shooter`, `entity_id`, `hit_pos`, `hit_block`, `hit_entity`, `hit_player` | `entities_arrows.rs` |
| **Niestandardowe** | `custom.<namespace>.<event>` | Tak | dowolna tabela Lua *(komunikacja między pluginami!)* | `events.emit(...)` |

---

## 6. Pełne API domenowe

Wszystkie poniższe moduły są dostępne w przestrzeni nazw `rc` (lub wstrzykiwane jako globalne biblioteki read-only):

### 6.1 `events` — Rejestracja i emisja zdarzeń
- `events.on(name, callback, opts?) -> ListenerHandle` (`opts = { priority = "normal", ignore_cancelled = true }`)
- `events.once(name, callback, opts?) -> ListenerHandle`
- `events.off(handle)`
- `events.emit(custom_name, payload_table) -> payload_table` *(pozwala pluginowi ekonomii emitować `custom.econ.balance_change`, na który reagują inne pluginy!)*

### 6.2 `commands` — Rejestracja komend czatu i konsoli
- `commands.register(name, spec)` — natywnie integruje się z `ServerCore::execute_command` oraz `/help`:
  - `aliases`: `{"is", "island"}`
  - `permission`: `"player" | "moderator" | "gamemaster" | "admin" | "owner"` lub custom node `"skyblock.admin"`
  - `usage`: `"/is <create|home|invite|reset>"`
  - `description`: tekst do `/help`
  - `player_only`: `bool`
  - `handler`: `function(ctx)` gdzie `ctx = { sender, player, args, raw, reply(msg) }`

### 6.3 `task` / `timer` — Deterministyczny Harmonogram i Korutyny (Source + Roblox style)
Oparty wyłącznie na `ServerCore::sim_time` / `tick_counter` (zero `Instant`, pauzuje się w SP):
- `task.after(seconds, fn) -> TaskHandle`
- `task.every(seconds, fn) -> TaskHandle`
- `task.after_ticks(ticks, fn) -> TaskHandle`
- `task.cancel(handle)`
- `task.spawn(fn) -> CoroutineHandle` — uruchamia korutynę; wewnątrz niej działają bez blokowania serwera:
  - `task.wait(seconds)`
  - `task.wait_ticks(ticks)`
  - `task.wait_event(event_name, predicate_fn?, timeout_secs?) -> event | nil` *(np. w fabule: czekaj aż gracz porozmawia z kowalem albo zabije 5 zombie!)*
  - `task.wait_dialog(player, dialog_spec) -> choice_id | nil` *(blokuje tylko korutynę tej rozmowy, dopóki gracz nie kliknie odpowiedzi w GUI!)*

### 6.4 `players` & obiekt `Player`
- Wyszukiwanie: `players.all()`, `players.count()`, `players.get(id)`, `players.by_name(nick)`, `players.in_world(world_id)`, `players.in_region(region_id)`.
- Odczyt: `p.id`, `p.name`, `p.world`, `p.pos`, `p.yaw`, `p.pitch`, `p.health`, `p.max_health`, `p.hunger`, `p.gamemode`, `p.is_dead`, `p.is_sneaking`, `p.is_sprinting`, `p.ping`, `p.permission_level`, `p.team`.
- Akcje:
  - `p:teleport(world_id, pos, yaw?, pitch?)` *(automatycznie resetuje `movement_auth` i wysyła `Teleport` z `teleport_id`)*
  - `p:set_velocity(vx, vy, vz)` *(automatycznie przyznaje `grant_knockback_credit`, by anticheat nie cofnął gracza!)*
  - `p:set_gamemode("survival" | "creative" | "adventure" | "spectator")`
  - `p:set_health(hp)`, `p:set_max_health(hp)`, `p:set_hunger(h)`, `p:heal()`, `p:damage(amount, cause?, attacker?)`, `p:kill()`
  - `p:set_fly(bool)`, `p:set_god(bool)`, `p:set_spawn(world_id, pos)`
  - `p:add_effect(effect, amplifier, duration)` / `p:clear_effects()`
  - `p:set_team(team_id | nil)`, `p:set_skin(skin_asset_id | nil)`
  - `p:kick(reason)`, `p:send_message(text)`, `p:send_title(title, subtitle?, fade_in?, stay?, fade_out?)`, `p:send_actionbar(text)`
  - `p:play_sound(sound_id, volume?, pitch?, pos?)`
  - Ekwipunek: `p.inv:give(item_spec)`, `p.inv:take(block_or_tag, count)`, `p.inv:count(block_or_tag)`, `p.inv:set_slot(section, idx, item_spec)`, `p.inv:get_slot(section, idx)`, `p.inv:held()`, `p.inv:clear()`.
  - Tagowanie sesyjne (RAM, znika po wylogowaniu): `p:set_temp(key, val)` / `p:get_temp(key)`.

### 6.5 `worlds` & obiekt `World`
- Zarządzanie światami/instancjami:
  - `worlds.main()` → domyślny Overworld (`WorldId(0)`), `worlds.rether()` → Rether (`WorldId(1)`)
  - `worlds.create(name, { env = "overworld"|"rether", generator = "default"|"superflat"|"void", seed = ..., persistent = bool }) -> World`
  - `worlds.clone_template(template_name, instance_name) -> World` *(instancja w pamięci dla meczu BedWars/minigry)*
  - `worlds.get(name_or_id) -> World | nil`
  - `worlds.destroy(world_id)` *(bezpiecznie przenosi graczy na fallback spawn i zwalnia RAM)*
- Operacje na blokach (wysokowydajne, w czystym Ruście):
  - `w:get_block(pos) -> block_name`, `w:set_block(pos, block_name, opts?)`
  - `w:fill(min, max, block_name)` *(jedna operacja w Rust, zbiorcza invalidacja chunków!)*
  - `w:replace(min, max, from_block, to_block)`
  - `w:get_chest(pos)` / `w:set_chest_slot(pos, slot, item_spec)` / `w:clear_chest(pos)`
  - `w:raycast(origin, dir, max_dist) -> { hit_pos, block_pos, face, block } | nil`
  - `w:set_time(ticks)`, `w:lock_time(bool)`, `w:set_weather("clear"|"rain"|"thunder", duration?)`
  - `w:set_rule(rule, value)` *(per-world gamerules: `pvp`, `mob_spawning`, `daylight_cycle`, `weather_cycle`, `explosions`, `block_drops`, `keep_inventory`, `fall_damage`, `hunger_drain`, `void_kill_y`)*
- Schematy i Snapshoty (natywnie w Rust):
  - `w:paste_schematic(schematic_name, origin, { rotation = 0|90|180|270, ignore_air = true }) -> bounds`
  - `w:save_schematic(name, min, max)` *(narzędzie dla budowniczych map w grze!)*
  - `w:snapshot(min, max) -> SnapshotHandle` / `w:restore_snapshot(handle)` *(błyskawiczny reset areny)*
- Efekty:
  - `w:spawn_particles(kind, pos, count, spread, color?)`
  - `w:strike_lightning(pos, visual_only?)`
  - `w:explode(pos, radius, { break_blocks = true, fire = false, damage = true })`
  - `w:play_sound(sound_id, pos, volume?, pitch?)`

### 6.6 `entities` — Moby, NPC, Hologramy, Przedmioty, Pociski
- `entities.spawn_mob(world, kind, pos, opts?) -> EntityHandle`
  - `opts`: `{ name = "Sklepikarz", name_visible = true, no_ai = true, invulnerable = true, silent = true, skin = "shopkeeper", max_health = 40, yaw = 180, tags = { "bw_shop", "team_red" } }`
- `entities.spawn_hologram(world, pos, lines_table) -> HologramHandle`
  - `holo:set_lines({ "&bDiamenty", "&eZa 12s" })`, `holo:move(pos)`, `holo:remove()`
- `entities.spawn_item(world, pos, item_spec, vel?) -> EntityHandle` *(np. generatory żelaza/złota/diamentów w BedWars)*
- `entities.spawn_projectile(world, kind, pos, vel, { shooter = p, damage = 6, explode_radius = 2.5, gravity = 0.0 }) -> EntityHandle` *(np. Fireball w BedWars, kula śnieżna, strzała fabularna!)*
- Operacje na encjach: `e:pos()`, `e:teleport(...)`, `e:set_velocity(...)`, `e:set_target(player_or_pos)`, `e:set_name(...)`, `e:has_tag(tag)`, `e:add_tag(tag)`, `e:remove()`.

### 6.7 `regions` — Natywne Strefy i Wyzwalacze (jak Source `trigger_*` / WorldGuard)
- `regions.define(id, world, min, max, flags?)`
  - `flags`: `{ pvp = false, build = false, break_blocks = false, interact = true, fall_damage = false, hunger = false, enter_message = "..." }`
- `regions.define_sphere(id, world, center, radius, flags?)`
- `regions.remove(id)`
- `regions.at(world, pos) -> { region_ids... }`
- **Zaleta wydajnościowa:** Sprawdzanie kolizji z regionami dzieje się w czystym Ruście (indeks przestrzenny po chunkach), a Lua jest budzone **wyłącznie** przy zmianie przynależności (`player.region_enter` / `player.region_leave`).

### 6.8 `ui` — Server-Driven HUD, Scoreboard, BossBar i Okna GUI
- **Scoreboard (Sidebar):**
  - `ui.sidebar_set(player, { title = "BEDWARS", lines = { "Czerwoni: [OK]", "Niebiescy: [X]", "", "Zabojstwa: 3" } })`
  - `ui.sidebar_clear(player)`
- **BossBar:**
  - `ui.bossbar_show(id, players_or_player, { title = "Smok Krypty", progress = 0.75, color = "purple" })`
  - `ui.bossbar_update(id, { progress = 0.5 })` / `ui.bossbar_hide(id)`
- **Grid GUI (Sklepy / Menu / Wybór trybu — jak Spigot Inventory GUI):**
  - `ui.open_grid(player, { id = "bw_shop", title = "Sklep BedWars", rows = 3, items = { [10] = { block = "wool", name = "Welna x16", lore = { "Koszt: 4 Zelaza" } }, ... } })`
  - `ui.close_modal(player)`
- **Dialog / Story GUI (Fabuły RPG — styl Source/RPG):**
  - `ui.open_dialog(player, { id = "elder_intro", speaker = "Starszy Wioski", portrait_skin = "elder", text = "Mrok nadchodzi...", choices = { { id = "accept", label = "Pomoge wam!" }, { id = "decline", label = "Nie mam czasu." } } })`

### 6.9 `teams` — Drużyny i Tagowanie
- `teams.create(id, { display = "RED", color = "#ff4444", prefix = "[RED] ", friendly_fire = false, show_nametags = true })`
- `teams.add(team_id, player)` / `teams.remove(team_id, player)` / `teams.members(team_id)` / `teams.delete(team_id)`.

### 6.10 `store` — Piaskownicowa Persystencja Danych
Zamiast dostępu do systemu plików (`io.open` wyłączone!), każdy plugin/tryb ma izolowany magazyn danych serializowany atomowo razem ze światem:
- `store.global:get(key)` / `store.global:set(key, table_or_val)`
- `store.player(player_or_name):get(key)` / `:set(key, val)` *(automatycznie zapisywane przy wylogowaniu i autosave)*
- `store.world(world):get(key)` / `:set(key, val)`
- Automatyczne limity rozmiaru (np. max 4 MB per plugin w `global`, max 64 KB per gracz), żeby błędny skrypt nie zapchał dysku ani RAM.

### 6.11 `items` — Konstruktor Niestandardowych Przedmiotów (ItemMeta)
- `items.create("stone_sword", { count = 1, name = "Ostrze Mrozu", lore = { "Spowalnia wrogow", "+2 obrazenia" }, tag = "rpg:frost_blade", unbreakable = true, glint = true })`
- Obsługuje zarówno bloki vanilla, jak i customowe itemy/bloki z `content/mod.json` (z istniejącego `features::modding`).

---

## 7. Brakujące fundamenty silnika i protokół `v11`

Samo osadzenie VM Lua nie wystarczy — poniższe konkretne rozbudowy w `ServerCore`, `world`, `player` i `net::protocol` odblokowują wszystkie założone tryby gry:

### 7.1 Multi-World + Generator `Void` (`src/features/world/` & `src/features/server/`)
- Dodać `WorldGeneratorType::Void` (generuje puste chunki `BlockId::Air` w O(1) — zero szumu Perlina, natychmiastowy streaming dla SkyBlock/BedWars/Parkour).
- Rozdzielić `DimensionEnv` (`Overworld` = niebo/słońce/pogoda, `Rether` = czerwień/mgła/brak słońca) od identyfikatora logicznego `WorldId(u16)`.
- W `ServerCore` zastąpić pojedynczy `world: ServerWorld` strukturą `worlds: WorldRegistry` (domyślnie `WorldId(0) = Overworld`, `WorldId(1) = Rether` dla 100% kompatybilności z obecnym kodem i zapisami `RUSTCRAFT11`).
- **Kluczowa optymalizacja RAM (szczególnie pod PS Vita):** klient nadal trzyma w pamięci tylko **aktywny świat gracza** (plus ewentualny portal preview). Przeniesienie gracza między `WorldId` (np. Lobby → Arena BedWars #3) wysyła pakiet `ServerPacket::WorldReset { env_dim, world_id }`, po czym klient czyści stare chunki/encje i odbiera nowe!

### 7.2 Nowe tryby gry gracza (`GameMode`)
Rozszerzyć `gamemode: u8` w `ServerPlayer`, `PlayerPermissions` i po stronie klienta:
- `0` = **Survival** (obecny)
- `1` = **Creative** (obecny)
- `2` = **Adventure** (brak możliwości ręcznego kopania/stawiania bloków, pełna obsługa `InteractBlock`, `InteractMob`, walki, kontenerów — baza pod **Parkour** i **Fabuły**)
- `3` = **Spectator** (latanie, brak kolizji z blokami/graczami, niewidzialność dla graczy żywych, brak interakcji ze światem — baza pod **BedWars** po śmierci i podgląd aren)

### 7.3 Format Schematów `.rcschem` (`src/features/world/schematic.rs`)
Lekki format binarny `RCSCHEM1` (kompresja `flate2`, spójna z `RCCHK2`):
- Nagłówek: `magic("RCSCHEM1")`, `width: u16`, `height: u16`, `depth: u16`, `origin_offset: (i16, i16, i16)`.
- Paleta użytych nazw/ID bloków (odporna na zmiany ID modów w przyszłości!).
- Tablica `blocks` + opcjonalna `fluid_meta` (orientacja schodów/łóżek/upraw).
- Opcjonalne tile entities (`ChestData`, `FurnaceData`) oraz nazwane markery pozycji (`markers: Vec<(String, IVec3)>` — np. `"bed_red"`, `"gen_diamond_1"`, `"spawn_blue"` w arenie BedWars!).

### 7.4 Rozszerzenie `ItemStack` o lekkie `meta_id`
Obecny `ItemStack` w `src/features/player/inventory/mod.rs` to:
```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ItemStack {
    pub block: BlockId,
    pub count: u8,
    pub durability: u16,
    pub meta_id: u32, // NOWE: 0 = brak customowych metadanych (zero alokacji dla 99% vanilla itemów!)
}
```
Serwer zarządza tabelą `ItemMetaTable` i wysyła klientowi pakiet `ServerPacket::ItemMetaSync { entries }` tylko dla aktywnie używanych `meta_id` (nazwa, lore, kolor, `glint`, `unbreakable`). Klient wyświetla nazwę i lore w tooltipie ekwipunku oraz nad hotbarem!

### 7.5 Nowe pakiety protokołu binarnego (`PROTOCOL_VERSION: 10 → 11`)

Wszystkie nowe pakiety są zaprojektowane lekko (kompaktowe kodowanie binarne, twarde limity bajtów jak w `SkinPayload` / `MAX_PACKET_SIZE`):

| Kierunek | Pakiet | Zastosowanie |
|---|---|---|
| **S → C** | `ServerPacket::WorldReset { world_id: u16, env_dimension: u8, spawn_x, spawn_y, spawn_z, time_of_day }` | Przełączenie klienta do innej instancji/areny bez ponownego łączenia TCP. |
| **S → C** | `ServerPacket::HudOverlay { op, ... }` | Operacje: `SetTitle`, `SetActionBar`, `SetSidebar`, `ClearSidebar`, `UpsertBossBar`, `RemoveBossBar`. |
| **S → C** | `ServerPacket::ScriptModalOpen { modal_id: u32, kind: Grid \| Dialog, payload }` | Otwarcie natywnego sklepu (siatka slotów) lub okna dialogu RPG na kliencie (PC/Android/Vita/Web). |
| **S → C** | `ServerPacket::ScriptModalClose { modal_id: u32 }` | Zamknięcie okna GUI przez serwer (np. po zakończeniu rundy). |
| **C → S** | `ClientPacket::ScriptModalAction { modal_id: u32, action_kind, index: u16, button: u8 }` | Kliknięcie slotu w sklepie, wybór opcji dialogowej lub zamknięcie okna (`Esc`). |
| **C → S** | `ClientPacket::UseHeldItem { dimension, target_block: Option<IVec3> }` | Użycie przedmiotu PPM w powietrzu lub na bloku (np. rzut Fireballem, kliknięcie kompasu lobby / itemu checkpointa). |
| **S → C** | `ServerPacket::ItemMetaSync { entries: Vec<ItemMetaEntry> }` | Synchronizacja customowych nazw, opisów (`lore`) i flag (`glint`) dla `meta_id > 0`. |
| **S → C** | `ServerPacket::HologramSync { ops: Vec<HologramOp> }` | Tworzenie/aktualizacja/usuwanie tekstu 3D w świecie. |
| **S → C** | `ServerPacket::TeamSync { teams, assignments }` | Drużyny, kolory nicków, prefiksy na liście graczy (`Tab`) i nad głowami. |
| **S → C** | `ServerPacket::CustomSound { sound_id, x, y, z, is_3d, volume, pitch }` | Odtworzenie dowolnego efektu dźwiękowego z silnika `features::audio` przez skrypt. |
| **S → C** | `ServerPacket::ParticleBurst { kind, dimension, x, y, z, count, spread, rgb }` | Cząsteczki wyzwalane przez skrypt (fajerwerki, magia, zniszczenie łóżka). |
| **S → C** | `ServerPacket::PlayerVelocity { vx, vy, vz }` | Bezpośrednie nadanie pędu graczowi (jump pady w Parkourze, fireball jump w BedWars). |
| **S → C** | `MobSyncEntry` *(rozszerzenie pól)* | `custom_name: Option<String>`, `flags: u8` (`NO_AI`, `INVULNERABLE`, `NAME_VISIBLE`), `skin_hash: Option<[u8; 32]>` *(ludzkie NPC z `RCSK`!)*. |

---

## 8. Struktura paczek: `plugins/` i `gamemodes/`

Wzorowana na połączeniu **Spigot (`plugins/`)** i **Garry's Mod / Source (`gamemodes/`)**:

```text
rustcraft-server/
├── server.properties              # gamemode-script=bedwars, scripts-enabled=true
├── mods/                          # Istniejące statyczne content-mody JSON
├── plugins/                       # Niezależne wtyczki działające w każdym trybie
│   ├── essentials/
│   │   ├── plugin.json
│   │   └── scripts/main.lua
│   └── anti_grief/
│       ├── plugin.json
│       └── scripts/main.lua
├── gamemodes/                     # Kompletne, samodzielne tryby gry
│   ├── bedwars/
│   │   ├── gamemode.json          # Manifest trybu (wersja API, ustawienia, zależności)
│   │   ├── scripts/
│   │   │   ├── main.lua           # Punkt wejścia
│   │   │   ├── arena.lua          # Maszyna stanów meczu (korutyna)
│   │   │   ├── shop.lua           # Sklep Grid GUI + NPC
│   │   │   └── generators.lua     # Generatory surowców + hologramy
│   │   ├── schematics/
│   │   │   ├── lobby.rcschem
│   │   │   └── arena_islands.rcschem
│   │   ├── content/
│   │   │   └── mod.json           # Opcjonalne custom bloki/itemy (sync przez ModSync!)
│   │   └── locales/
│   │       ├── en.json
│   │       └── pl.json
│   ├── skyblock/
│   ├── parkour/
│   └── story_crypt_of_rust/
└── world/
    └── script_data/               # Atomowy zapis `store.*` dla pluginów i trybu
```

### Manifest `gamemode.json` / `plugin.json`
```json
{
  "id": "bedwars",
  "name": "RustCraft BedWars",
  "version": "1.0.0",
  "api_version": 1,
  "author": "Community",
  "entry": "scripts/main.lua",
  "load_order": "gamemode",
  "dependencies": [],
  "default_world_generator": "void",
  "content_mod": "content/mod.json",
  "limits": {
    "max_memory_mb": 16,
    "max_instructions_per_event": 150000
  }
}
```

### Wsparcie dla map fabularnych w Singleplayerze
Folder zapisu (lub paczka mapy) może zawierać podkatalog `scripts/` + `gamemode.json`. Kiedy gracz uruchamia taką mapę w Singleplayerze, `LocalServerSession` automatycznie ładuje skrypt z katalogu zapisu — z pełnym sandboxem, korutynami dialogowymi i GUI — **bez żadnej różnicy względem serwera dedykowanego**.

---

## 9. Bezpieczeństwo, Sandbox, Watchdog i Hot-Reload

1. **Ścisły Sandbox VM:**
   - Wyłączone biblioteki niebezpieczne: `io`, `os` (poza bezpiecznym `os.clock`/`os.difftime` mapowanym na `sim_time`), `package.loadlib`, `package.cpath`, pełny `debug`.
   - `require("foo.bar")` rozwiązuje wyłącznie ścieżki względne wewnątrz `<paczka>/scripts/` z walidacją braku `..` i symlink escape.
   - Zero dostępu do sieci (HTTP/TCP) w domyślnym profilu bezpieczeństwa.
2. **Watchdog CPU (Fuel / Instruction Budget):**
   - Każde wywołanie callbacka dostaje limit instrukcji VM (domyślnie `100_000` kroków) oraz współdzielony budżet ticka dla wszystkich skryptów (`15 ms` z `50 ms` przy 20 TPS).
   - Przekroczenie limitu przerywa aktualną korutynę/event z błędem `ScriptTimeoutError`, wypisuje pełny Lua stacktrace do `server_error!` i inkrementuje licznik błędów pluginu.
   - Po np. 10 kolejnych timeoutach w jednym pluginie, serwer automatycznie przełącza plugin w stan `Suspended` (z komunikatem dla adminów), chroniąc TPS reszty serwera.
3. **Limit pamięci (Memory Cap):**
   - Alokator VM zlicza bajty per-plugin (np. 16 MB PC / 4 MB PS Vita). Przekroczenie zwraca kontrolowany błąd OOM w VM zamiast crashu procesu `panic = "abort"`.
4. **Hot-Reload (`/script reload [id]`):**
   - Wywołuje hook `server.unload` / `plugin.disable` → automatycznie sprząta wszystkie zasoby zarejestrowane przez dany plugin (listenery `events`, timery `task`, komendy `commands`, tymczasowe hologramy/GUI) poprzez **Resource Ownership Tracking** (`OwnerId`) → parsuje i ładuje nową wersję skryptów → zachowuje dane z `store.*` → wywołuje `plugin.enable`!
   - Brak wycieków listenerów ani "duchów" po przeładowaniu skryptu w locie.
5. **Narzędzia DX (Developer Experience):**
   - `/script list` — lista aktywnych pluginów/trybu, stan (`Active` / `Faulted` / `Disabled`), zużycie RAM.
   - `/script profile [seconds]` — mini-profiler (jak Paper Timings / Spark): tabela `plugin_id | event | calls | avg_us | max_us`.
   - **Auto-generowany plik `types/rustcraft_api.lua`** (adnotacje LuaLS / EmmyLua) — daje twórcom w VS Code pełne autouzupełnianie, dokumentację inline i statyczne sprawdzanie typów bez żadnego pluginu do IDE.
   - **Headless Test Runner:** `rustcraft-server --test-script <ścieżka>` uruchamia `ServerCore` z `WorldPersistence::Memory`, pozwala skryptom symulować fałszywych graczy (`test.spawn_bot`, `test.tick(20)`) i asercje w CI.

---

## 10. Przykłady praktyczne w Lua

Poniższe cztery skrócone przykłady weryfikują kompletność projektu — pokazują, że **bez ani jednej linii w Ruście** można napisać cztery diametralnie różne tryby gry.

### Przykład A: SkyBlock (Void + Schemat + Ochrona Wyspy + Generator Bruku)
```lua
local islands = store.global:get("islands") or {}
local GRID_STEP = 256

commands.register("is", {
    usage = "/is <create|home>",
    description = "Zarzadzanie wyspa SkyBlock",
    player_only = true,
    handler = function(ctx)
        local p = ctx.player
        local sub = ctx.args[1] or "home"
        if sub == "create" then
            if islands[p.name] then return ctx.reply("Masz juz wyspe!") end
            local idx = (store.global:get("next_idx") or 0) + 1
            store.global:set("next_idx", idx)

            local ox = (idx % 64) * GRID_STEP
            local oz = math.floor(idx / 64) * GRID_STEP
            local origin = { x = ox, y = 32, z = oz }
            local w = worlds.main() -- skonfigurowany jako generator = "void"

            w:paste_schematic("starter_island", origin, { ignore_air = true })
            regions.define("is_" .. p.name, w,
                { x = ox - 48, y = 0, z = oz - 48 },
                { x = ox + 48, y = 63, z = oz + 48 }
            )
            islands[p.name] = { spawn = { x = ox + 2.5, y = 35.0, z = oz + 2.5 }, members = {} }
            store.global:set("islands", islands)

            p:teleport(w, islands[p.name].spawn)
            p:send_title("SKYBLOCK", "Twoja wyspa zostala utworzona!")
        elseif sub == "home" and islands[p.name] then
            p:teleport(worlds.main(), islands[p.name].spawn)
        end
    end
})

-- Ochrona przed niszczeniem cudzej wyspy
events.on("block.break", function(ev)
    for _, reg_id in ipairs(regions.at(ev.world, ev.pos)) do
        local owner = reg_id:match("^is_(.+)$")
        if owner and owner ~= ev.player.name then
            ev.cancelled = true
            ev.player:send_actionbar("Nie mozesz kopac na wyspie gracza " .. owner)
            return
        end
    end
end, { priority = "lowest" })
```

### Przykład B: BedWars (Instancja Areny + Korutyna Meczu + Sklep GUI + Łóżka)
```lua
local function run_match(arena_name, lobby_players)
    task.spawn(function()
        local w = worlds.clone_template(arena_name, "bw_" .. math.random(10000))
        w:set_rule("daylight_cycle", false)
        w:set_time(6000)

        local beds_alive = { red = true, blue = true }
        local shop_npc = entities.spawn_mob(w, "villager", { x = 10.5, y = 34, z = 4.5 }, {
            name = "Sklep Przedmiotow", name_visible = true, no_ai = true, invulnerable = true,
            tags = { "bw_shop" }
        })

        -- Generator diamentow z hologramem
        local holo = entities.spawn_hologram(w, { x = 0.5, y = 36.2, z = 0.5 }, { "Diamenty", "Za 30s" })
        local gen_timer = task.every(1.0, function(sec)
            local rem = 30 - (sec % 30)
            holo:set_lines({ "Diamenty", "Za " .. rem .. "s" })
            if rem == 30 then
                entities.spawn_item(w, { x = 0.5, y = 34.5, z = 0.5 }, items.create("diamond", { count = 1 }))
            end
        end)

        -- Odliczanie bez callback-hell dzieki korutynie!
        for i = 5, 1, -1 do
            for _, p in ipairs(lobby_players) do
                p:send_title("START ZA " .. i, "Przygotuj sie!", 0.1, 0.8, 0.1)
                p:play_sound("click", 1.0, 1.2)
            end
            task.wait(1.0)
        end

        -- Ochrona lozek i finalna eliminacja
        local h_break = events.on("block.break", function(ev)
            if ev.world ~= w or ev.block ~= "bed" then return end
            local team = get_bed_team(ev.pos)
            if team == ev.player.team then
                ev.cancelled = true
                ev.player:send_actionbar("Nie mozesz zniszczyc wlasnego lozka!")
            elseif team and beds_alive[team] then
                beds_alive[team] = false
                w:strike_lightning(ev.pos, true)
                for _, p in ipairs(players.in_world(w)) do
                    p:send_title("LOZKO ZNISZCZONE!", "Druzyna " .. team .. " stracila respawn!")
                end
            end
        end)

        -- Oczekiwanie na warunek zwyciestwa i czyszczenie instancji
        wait_until_winner(w, beds_alive)
        events.off(h_break)
        task.cancel(gen_timer)
        task.wait(5.0)
        worlds.destroy(w)
    end)
end

-- Sklepikarz otwierajacy natywne Grid GUI
events.on("entity.interact", function(ev)
    if ev.entity:has_tag("bw_shop") then
        ev.cancelled = true
        ui.open_grid(ev.player, {
            id = "bw_shop", title = "Sklep BedWars", rows = 3,
            items = {
                [11] = items.create("wool", { count = 16, name = "Welna x16", lore = { "Koszt: 4 Zelaza" } }),
                [13] = items.create("stone_sword", { name = "Kamienny Miecz", lore = { "Koszt: 10 Zelaza" } }),
                [15] = items.create("tnt", { name = "Kula Ognia", lore = { "Koszt: 40 Zelaza" }, tag = "bw:fireball" }),
            }
        })
    end
end)
```

### Przykład C: Parkour (Strefy Checkpointów + Stoper ActionBar + Jump Pad + Rekordy)
```lua
local checkpoints = {
    [1] = { min = { x = 10, y = 30, z = 0 }, max = { x = 12, y = 33, z = 2 }, spawn = { x = 11.5, y = 31, z = 1.5 } },
    [2] = { min = { x = 28, y = 35, z = -4 }, max = { x = 30, y = 38, z = -2 }, spawn = { x = 29.5, y = 36, z = -3.5 } },
}

for idx, cp in ipairs(checkpoints) do
    regions.define("pk_cp_" .. idx, worlds.main(), cp.min, cp.max)
end

events.on("player.region_enter", function(ev)
    local idx = tonumber(ev.region_id:match("^pk_cp_(%d+)$"))
    if not idx then return end
    local p = ev.player
    if (p:get_temp("pk_cp") or 0) < idx then
        p:set_temp("pk_cp", idx)
        p:send_actionbar("Checkpoint #" .. idx .. " zapisany!")
        p:play_sound("level_up", 1.0, 1.4)
        ev.world:spawn_particles("sparkle", p.pos, 20, 0.5, { 0.2, 1.0, 0.4 })
    end
end)

-- Jump Pad na zlotym bloku
events.on("player.move_block", function(ev)
    local below = { x = ev.to_block.x, y = ev.to_block.y - 1, z = ev.to_block.z }
    if ev.world:get_block(below) == "gold_block" then
        ev.player:set_velocity(0.0, 12.5, 0.0) -- ServerCore automatycznie przyznaje knockback_credit!
        ev.player:play_sound("click", 1.0, 1.8)
    end
end)
```

### Przykład D: Skryptowana Fabuła RPG (NPC ze skinem + Dialog Korutynowy + BossBar + Tajne Drzwi)
```lua
events.on("entity.interact", function(ev)
    if not ev.entity:has_tag("npc_archmage") then return end
    ev.cancelled = true
    local p = ev.player
    local pstore = store.player(p)

    task.spawn(function()
        if pstore:get("crypt_opened") then
            ui.open_dialog(p, {
                id = "mage_done", speaker = "Arcymag Valen",
                text = "Krypta stoi otworem. Powodzenia, wedrowcze!",
                choices = { { id = "ok", label = "Wyruszam." } }
            })
            return
        end

        local choice = task.wait_dialog(p, {
            id = "mage_intro",
            speaker = "Arcymag Valen",
            portrait_skin = "archmage",
            text = "Starozytna Krypta Rdzy przebudzila sie. Czy podejmiesz probe?",
            choices = {
                { id = "accept", label = "Otworz brame, jestem gotow." },
                { id = "later",  label = "Wroce pozniej." }
            }
        })

        if choice == "accept" then
            pstore:set("crypt_opened", true)
            p:send_title("ROZDZIAL I", "Krypta Rdzy", 0.5, 2.5, 0.5)
            local w = ev.world
            w:strike_lightning({ x = 42, y = 32, z = -10 }, true)
            task.wait(0.8)
            -- Otwarcie kamiennej bramy w swiecie
            w:fill({ x = 41, y = 31, z = -10 }, { x = 43, y = 34, z = -10 }, "air")
            w:spawn_particles("smoke", { x = 42, y = 32.5, z = -10 }, 40, 1.2)

            -- Spawn Bossa z BossBarem
            local boss = entities.spawn_mob(w, "reaper", { x = 42.5, y = 31, z = -24.5 }, {
                name = "Straznik Krypty", name_visible = true, max_health = 80, tags = { "crypt_boss" }
            })
            ui.bossbar_show("crypt_boss_bar", p, { title = "Straznik Krypty", progress = 1.0, color = "red" })
        end
    end)
end)
```

---

## 11. Mapa docelowa plików

Zgodnie z zasadą 90/10 i limitem 150–350 LOC na plik z `AGENTS.md` (zero `#[cfg]` w `src/features/`):

```text
src/features/
├── scripting/                       # NOWY MODUŁ: VM Lua 5.4, sandbox, korutyny, store, loader
│   ├── mod.rs                       # Wąska fasada `pub use` (ScriptHost, ScriptError, ScriptConfig)
│   ├── host.rs                      # Cykl życia pluginów/trybu, Resource Ownership, hot-reload
│   ├── manifest.rs                  # Parser plugin.json / gamemode.json + walidacja zależności
│   ├── vm.rs                        # Wrapper na pure-Rust Lua VM + fuel watchdog + memory cap
│   ├── sandbox.rs                   # Budowa bezpiecznego _ENV, izolowane require()
│   ├── scheduler.rs                 # Timery (after/every) i silnik korutyn (task.wait / wait_event)
│   ├── store.rs                     # Persystentny magazyn global/player/world (atomowy zapis)
│   ├── profiler.rs                  # Pomiar us/tick i wywołań na potrzeby `/script profile`
│   ├── bindings/                    # Rozbite bindowania API na małe pliki (<250 LOC każdy)
│   │   ├── mod.rs
│   │   ├── events_bind.rs
│   │   ├── commands_bind.rs
│   │   ├── players_bind.rs
│   │   ├── worlds_bind.rs
│   │   ├── entities_bind.rs
│   │   ├── regions_bind.rs
│   │   ├── ui_bind.rs
│   │   └── items_teams_bind.rs
│   └── tests.rs                     # Testy integracyjne (sandbox escape, timeout, hot-reload, korutyny)
│
├── server/
│   ├── api/                         # NOWY PODMODUŁ: Natywne API niezależne od VM (Spigot Core)
│   │   ├── mod.rs
│   │   ├── event_bus.rs             # Rejestr zdarzeń z priorytetami, Cancellable, Monitor
│   │   ├── events.rs                # Silnie typowane struktury zdarzeń (BlockBreakEvent, itp.)
│   │   ├── regions.rs               # Natywny indeks przestrzenny AABB/Sphere + RegionEnter/Leave
│   │   ├── teams.rs                 # Drużyny, friendly fire, kolory/prefiksy
│   │   ├── ui_state.rs              # Aktywne modale (Grid/Dialog), BossBary, Sidebary per gracz
│   │   ├── item_meta.rs             # Tabela ItemMetaStore (meta_id -> nazwa/lore/tag/glint)
│   │   └── commands_script.rs       # Rejestr komend dynamicznych wpięty w execute_command()
│   ├── worlds.rs                    # NOWY: WorldRegistry (multi-world, instancje, template clone)
│   └── core.rs                      # Wpięcie `scripts: Option<Box<ScriptHost>>`, `with_scripts()`
│
├── world/
│   ├── biome.rs                     # Dodanie `WorldGeneratorType::Void`
│   └── schematic.rs                 # NOWY: Format RCSCHEM1 + wklejanie/zapis/snapshoty regionów
│
├── net/protocol/
│   └── types.rs / entries.rs / codec.rs  # Rozszerzenie protokołu v10 -> v11
│
└── ui/
    ├── hud/script_hud.rs            # NOWY: Render Scoreboard (sidebar), Title/Subtitle, ActionBar, BossBar
    └── script_modal/                # NOWY: Render Grid GUI (sklepy) oraz Dialog Panel (fabuły)
        ├── mod.rs
        ├── grid_ui.rs
        └── dialog_ui.rs
```

---

## 12. Plan wdrożenia fazami i ryzyka

### Roadmap wdrożenia (F0 → F6)

| Faza | Zakres | Kamień milowy / Test akceptacyjny |
|---|---|---|
| **F0: Fundamenty i unifikacja `modding`** | Podpięcie istniejących `ModCommandDef` pod `ServerCore::execute_command`. Dodanie `WorldGeneratorType::Void` oraz `GameMode::{Adventure, Spectator}` w `ServerCore` i kliencie. | Serwer uruchamia świat Void; gracz w `Adventure` nie niszczy bloków, ale klika dźwignie/drzwi; `Spectator` lata bez kolizji. |
| **F1: Native Server API (`server/api/`)** | Implementacja `EventBus` (priorytety + cancel + mutate), `RegionManager`, `CommandRegistry` i `with_scripts()` w `ServerCore`. Wpięcie hooków w `chunk_stream`, `player_state`, `sim_interact`, `entities`, `packet_dispatch`. | Testy jednostkowe w Rust: anulowanie kopania bloku, modyfikacja obrażeń PvP, detekcja wejścia do regionu, ochrona przed rekurencją zdarzeń. |
| **F2: Lua 5.4 VM + Sandbox + Scheduler (`features/scripting/`)** | Osadzenie pure-Rust VM (`piccolo`), sandbox `_ENV`, watchdog `fuel` + limit pamięci, `scheduler` z korutynami (`task.wait`), `store.*` i `Resource Ownership` pod hot-reload (`/script reload`). | Skrypt z `while true do end` zostaje przerwany w <5 ms bez spadku TPS; komenda `/script reload` przeładowuje plugin bez restartu; `cargo check` przechodzi na Linux, Windows, PS Vita, Android i WASM. |
| **F3: Protokół v11 + Server-Driven UI & UX** | Pakiety `HudOverlay`, `ScriptModalOpen/Action`, `UseHeldItem`, `ItemMetaSync`, `CustomSound`, `ParticleBurst`, `PlayerVelocity`, `TeamSync`. Renderowanie na kliencie (software + WGPU + Vita GXM + WebGL poprzez istniejącą warstwę `features::ui::draw`). | Skrypt otwiera sklep Grid GUI i okno dialogu RPG, wyświetla Sidebar, Title, ActionBar i BossBar; kliknięcie w sklepie daje przedmiot z custom nazwą i lore. |
| **F4: Multi-World, Schematy `.rcschem`, NPC i Hologramy** | `WorldRegistry` + `WorldReset`, format binarny `RCSCHEM1` (paste/save/snapshot), rozszerzenie `MobSyncEntry` o NPC (`no_ai`, `invulnerable`, `custom_name`, skin `RCSK`), `HologramSync`. | Komenda wkleja wyspę SkyBlock w <2 ms; arena BedWars klonuje się z szablonu w pamięci i po meczu zwalnia 100% RAM; NPC z ludzkim skinem stoi w miejscu i otwiera dialog. |
| **F5: Integracja Singleplayer + DX** | Ładowanie `saves/slot_X/scripts/` przez `LocalServerSession`, `/script profile`, generator `types/rustcraft_api.lua` (LuaLS), headless `--test-script`. | Mapa przygodowa ze skryptem działa 1:1 w Singleplayerze i na serwerze dedykowanym; VS Code podpowiada całe API RustCraft. |
| **F6: Pakiet referencyjnych trybów i dokumentacja** | Cztery oficjalne, działające szablony w repozytorium: `gamemodes/parkour`, `gamemodes/skyblock`, `gamemodes/bedwars_mini`, `gamemodes/story_demo` + podręcznik `SCRIPTING_GUIDE.md`. | Każdy z 4 trybów przechodzi automatyczny test integracyjny w headless `ServerCore`. |

### Kluczowe ryzyka techniczne i jak im zapobiegamy

| Ryzyko | Skutek | Mitygacja w projekcie |
|---|---|---|
| **Anticheat `movement_auth.rs` cofa skryptowy ruch** | Jump pady (Parkour) lub knockback Fireballa (BedWars) wywołują rubberbanding. | `player:set_velocity()` automatycznie wywołuje `ServerCore::grant_knockback_credit`, a `player:teleport()` używa `emit_teleport` + `reset_player_movement_state`. |
| **Re-entrancy i zapętlenie eventów** | `block.place` wywołuje `set_block`, co wywołuje kolejne `block.place` → stack overflow. | Domyślne `fire_events = false` na mutacjach ze skryptów + twardy limit `MAX_SCRIPT_DEPTH = 8`. |
| **Budżet RAM na PS Vita (180 MB)** | Multi-world lub duży skrypt powoduje OOM przy `panic = "abort"`. | Klient trzyma zawsze tylko 1 aktywny świat (`WorldReset` zwalnia stare chunki); VM ma twardy memory cap (4 MB na Vita, 16 MB na PC). |
| **Koszt zdarzenia `PlayerMove`** | Wywoływanie Lua 20 razy/s × 50 graczy = 1000 wywołań/s zabija TPS. | Brak surowego `player.move` co tick — zamiast tego tylko `player.move_block` (zmiana kratki `IVec3`) oraz natywny `RegionManager` w Rust emitujący `region_enter`/`region_leave`. |
| **Niezgodność tekstur `ModSync` w locie** | Tryb używa customowych bloków w `content/mod.json`, a klient nie odświeża atlasu bez restartu. | Docelowo rozbudowa `ModSync` o przebudowę customowych warstw `222..=255` tablicy tekstur przy dołączeniu do serwera (lub jawny restart tylko gdy hash paczki modów uległ zmianie). |
| **Wyciek zasobów przy `/script reload`** | Zdublowane timery, listenery i hologramy po przeładowaniu skryptu. | Każdy listener, timer, komenda, region i hologram ma przypisany `OwnerId(PluginId)` — `unload()` deterministycznie zwalnia wszystko, co należy do przeładowywanego pluginu. |
