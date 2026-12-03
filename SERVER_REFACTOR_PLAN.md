# Plan refaktoru: Unified `ServerCore` (Singleplayer = Lokalny Serwer) + naprawa 5 błędów `rustcraft-server`

> **Lokalizacja pliku:** `SERVER_REFACTOR_PLAN.md` (trwały plik w katalogu głównym repozytorium).  
> **Status ogólny:** `GOTOWE (ukończono Fazy 0–10)`.

---

## Zasady aktualizacji postępu dla modelu AI (OBOWIĄZKOWE)

> **INSTRUKCJA DLA KAŻDEGO AGENTA WDRAŻAJĄCEGO TEN PLAN:**
> 1. **Na starcie każdej sesji / tury** przeczytaj ten plik, sprawdź tabelę statusów faz, checklistę (`[ ]` / `[~]` / `[x]`) oraz ostatnie wpisy w sekcji **Dziennik postępu**, aby dokładnie wiedzieć, na czym skończono pracę — nawet po utracie kontekstu.
> 2. **Na bieżąco aktualizuj ten plik w trakcie wdrożenia:**
>    - Przy rozpoczęciu fazy zmień jej status w tabeli na `W TOKU` oraz oznacz bieżące zadanie jako `[~]`.
>    - Natychmiast po ukończeniu każdego zadania zmień `[~]`/`[ ]` na `[x]`.
>    - Po zakończeniu całej fazy zmień jej status w tabeli na `GOTOWE`, dopisz wpis w sekcji **Dziennik postępu** (data, hash commitu Git, lista kluczowych plików, wynik `cargo check`/`cargo test` oraz ewentualne uwagi/odchylenia) i zapisz ten plik **zanim** przejdziesz do kolejnej fazy.
> 3. **Checkpointy Git (`AGENTS.md`):** Po każdej ukończonej fazie uruchom wymagane `cargo check` / `cargo test` i zrób osobny commit (wraz z aktualizacją tego pliku). Nie zostawiaj wielu faz niecommitowanych.
> 4. **Zasady `AGENTS.md`:** Zero `#[cfg]` w `src/features/` i `src/core/`; trzymaj nowe pliki w 150–350 LOC (twardy split >400–450 LOC); aktualizuj mapę `src/` w `AGENTS.md` po dodaniu nowych modułów.

---

## Tabela statusów faz

| Faza | Zakres | Status | Commit |
|---|---|---|---|
| **Faza 0** | Protokół v5 + `Chunk.biomes` + migracja `playerdata` (`v4 -> v5`) | `GOTOWE` | `(zacommitowane)` |
| **Faza 1** | Szkielet `ServerCore` + System permisji i blokada Creative/Fly (**Błąd #1**) | `GOTOWE` | `(zacommitowane)` |
| **Faza 2** | `ServerWorld` + Chunk Streaming + Persystencja (**Błąd #4**) | `GOTOWE` | `(zacommitowane)` |
| **Faza 3** | Portale i Wymiary w `ServerCore` (**Błąd #2**) | `GOTOWE` | `(zacommitowane)` |
| **Faza 4** | Stan śmierci i Respawn w `ServerCore` (**Błąd #3**) | `GOTOWE` | `(zacommitowane)` |
| **Faza 5** | Symulacja świata, mobów, itemów i strzał w `ServerCore` (**Błąd #5** + usunięcie `mob_authority_id`) | `GOTOWE` | `(zacommitowane)` |
| **Faza 6** | Przepięcie Singleplayera na `LocalInProcess(ServerCore)` + ujednolicenie Host LAN/Relay | `GOTOWE` | `(zacommitowane)` |
| **Faza 7** | Autorytatywny ekwipunek, crafting, zużycie bloków/narzędzi i transakcje kontenerów (**Anti-Item/Inventory Spoof**) | `GOTOWE` | `(zacommitowane)` |
| **Faza 8** | Autorytatywne zdrowie, głód, śmierć i walka na serwerze (**Anti-GodMode & Anti-Damage Spoof**) | `GOTOWE` | `a644583` |
| **Faza 9** | Walidacja ruchu (Anti-Fly/Speed/NoClip), przejść wymiarów, rate-limiting i ochrona OP (`/auth`) | `GOTOWE` | `a644583` |
| **Faza 10** | Testy bezpieczeństwa i integracyjne E2E, weryfikacja targetów i aktualizacja `AGENTS.md` | `GOTOWE` | `a644583` |

---

## 1. Wizja architektoniczna: Jedna symulacja (`ServerCore`) dla SP i MP

Zamiast utrzymywać dwie rozbieżne ścieżki symulacji (klientową w singleplayerze + `mob_authority_id` na multiplayerze), **cała autorytatywna symulacja gry** zostaje przeniesiona do czystego, wolnego od `#[cfg]` i niezależnego od TCP silnika **`ServerCore`**.

```mermaid
flowchart TB
    subgraph Core["ServerCore (100% symulacji — zero #[cfg], zero TCP)"]
        SW["ServerWorld (Overworld + Rether, ChunkGen, Persystencja)"]
        SIM["Symulacja: płyny, piasek, farming, ruststone, TNT, piece, pogoda, czas"]
        ENT["Byty: MobManager, ServerArrows, ServerItems"]
        PRT["Portale (1:8 linking, walidacja, budowa/niszczenie)"]
        PRM["Permisje (PermissionLevel 0..4, OpsStore, GameMode, Komendy)"]
    end

    subgraph Transports["Warstwa transportu"]
        LOCAL["LocalInProcess (Singleplayer: PC, PS Vita, Android, WASM)<br/>zero TCP, zero flate2, zero-copy Arc&lt;Vec&lt;u8&gt;&gt;"]
        TCP["TcpServerAdapter (rustcraft-server + Host LAN/Relay)<br/>Protokół binarny v5 + flate2 ChunkData"]
    end

    subgraph Client["RustCraftApp (Thin Client)"]
        REN["Renderowanie 3D/HUD (Software, WGPU, Vita GXM, WebGL2)"]
        INP["Wejście, ruch lokalny (prediction), audio, cząsteczki, UI"]
    end

    Core --> LOCAL --> Client
    Core --> TCP --> Client
```

### Jak ta architektura rozwiązuje wszystkie 5 błędów + ograniczenia platform
1. **Błąd #1 (Brak permisji / każdy ma Creative):** `ServerCore` jest jedynym źródłem prawdy dla `GameMode`, `PermissionLevel` (`0..=4`) i `allow_fly`. Klient nie wykonuje komend admina lokalnie i nie może przełączyć Creative/Fly bez zgody serwera. W Singleplayerze lokalny gracz dostaje poziom `4` (Owner).
2. **Błąd #2 (Portale niewidoczne dla innych):** `ServerCore` zarządza rejestrem `portals: Vec<PortalLink>` w obu wymiarach, buduje ramkę w `other_dim`, broadcastuje `PortalAdded`/`PortalRemoved` i automatycznie pre-streamuje chunki `other_dim` wszystkim graczom w pobliżu portalu.
3. **Błąd #3 (Martwy gracz nadal widoczny do respawnu):** `ServerCore` śledzi `is_dead` każdego gracza, natychmiast rozsyła `PlayerState { is_dead: true }`, blokuje PvP/kolizje/targetowanie mobów na martwym graczu i przywraca go dopiero po `PlayerRespawn`.
4. **Błąd #4 (Generowanie świata po stronie serwera jak w Minecraft):** Wyłącznie `ServerCore` generuje chunki (klient nigdy nie dostaje `seed` w MP i nie uruchamia `Chunk::generate`). `ServerCore` streamuje `ChunkData` / `ChunkUnload` w zasięgu `view_distance` i persystuje zmodyfikowane chunki na dysku.
5. **Błąd #5 (Strzały szkieletów nie dają się podnieść ani nie znikają):** Całkowicie znika `mob_authority_id` i `WorldSnapshot.arrows`. `ServerCore` symuluje zarówno moby (szkielety), jak i wszystkie strzały (balistyka, kolizje z blokami/graczami/mobami, atomowe podnoszenie bez duplikacji, czysty despawn).
6. **PS Vita (180 MB RAM) i WASM (brak wątków / brak `TcpListener`):**
   - W Singleplayerze `LocalInProcess` **nie używa TCP ani `flate2`**, a chunki przekazuje przez **`Arc::clone(&chunk.blocks)` i `Arc::clone(&chunk.biomes)`** (zero duplikacji RAM na PS Vita).
   - Na WASM (`supports_threads == false`) `ServerCore` tickuje synchronicznie z budżetem klatki w głównym wątku — żadnych wątków ani socketów w Singleplayerze.
   - W `GameState::Paused` w czystym Singleplayerze (1 lokalny gracz, bez otwartego LAN) aplikacja po prostu nie wywołuje `local_server.tick(dt)` — zachowana klasyczna pauza zatrzymująca świat.

---

## 2. Docelowy podział modułów (`src/features/server/`)

- `src/features/server/mod.rs` — publiczna fasada `pub use` (`ServerCore`, `ServerConfig`, `ServerStorage`, `LocalSession`, `ServerOutgoing`).
- `src/features/server/core.rs` — `ServerCore`, pętla `tick(dt)`, zarządzanie graczami (`ServerPlayer`), dyspozytor `ClientPacket`.
- `src/features/server/permissions.rs` — `PermissionLevel` (`0..=4`), `OpsStore` (`ops.txt` w formacie `nick` i `nick:level`), walidacja uprawnień komend i `GameMode`.
- `src/features/server/commands.rs` — ujednolicona obsługa komend czatu i konsoli (`/gamemode`, `/fly`, `/give`, `/tp`, `/time`, `/weather`, `/heal`, `/kill`, `/clear`, `/effect`, `/spawn`, `/spawnmob`, `/kick`, `/op`, `/deop`, `/perms`, `/seed`, `/list`, `/tell`, `/tps`, `/save-all`, `/help`).
- `src/features/server/world_store.rs` — `ServerWorld` (Overworld + Rether `HashMap<(i32, i32), ServerChunk>`), pula wątków generacji (`worker_thread_count`), leniwy cache `flate2` dla TCP oraz `WorldPersistence`:
  - `WorldPersistence::Directory(PathBuf)` — dla `rustcraft-server` (`world/level.dat`, `world/overworld/c.<cx>.<cz>.rc`, `world/rether/c.<cx>.<cz>.rc`).
  - `WorldPersistence::SaveSlot(u8)` — dla Singleplayera (pełna kompatybilność z istniejącymi plikami `rustcraft_world_XX.bin` formatu `RUSTCRAFT9`).
  - `WorldPersistence::Memory` — dla testów jednostkowych.
- `src/features/server/chunk_stream.rs` — śledzenie `loaded_chunks` per gracz, streaming `ChunkData`/`ChunkUnload` (TCP: skompresowane `flate2`, budżet 12/tick; Local: zero-copy `Arc<Vec<u8>>`), pre-streaming `other_dim` wokół portali w promieniu 48 bloków.
- `src/features/server/portals.rs` — serwerowe wykrywanie ramki, 1:8 linking + spirala kolizji, budowanie/niszczenie portalu w `other_dim`, broadcast `PortalSync`/`PortalAdded`/`PortalRemoved`.
- `src/features/server/simulation.rs` — przeniesiona z klienta symulacja świata: `advance_time`, płyny/piasek/liście (`simulate_materials`), `tick_farming`, `update_primed_tnts` + eksplozje, `update_ruststone`, `update_furnaces`, `update_weather` + pioruny, obsługa skrzyń/pieców/łóżek/drzwi/dźwigni/przycisków.
- `src/features/server/entities.rs` — serwerowy `MobManager` (Overworld + Rether), `ServerItemEntity` (unikalne `id`, fizyka, spalanie w lawie, atomowe podnoszenie, despawn po 300s), `ServerArrow` (unikalne `id`, balistyka, kolizja z blokami/graczami/mobami, odklejanie po wykopaniu bloku, atomowe podnoszenie, despawn po 30s).
- `src/features/net/server/` — cienki adapter TCP + LAN Discovery + Relay Bridge + stdin konsoli (`runner.rs`, `client_io.rs`, `config.rs`) delegujący całą logikę gry do `ServerCore`.

---

## 3. Szczegółowa checklista faz wdrożenia

### Faza 0: Protokół v5, `Chunk.biomes` i kompatybilność wsteczna `playerdata`
- [x] Podbić `PROTOCOL_VERSION` z `4` na `5` w `src/features/net/protocol/types.rs` i zaktualizować `codec.rs` (oraz wydzielić `entries.rs` i `snapshot_codec.rs` zgodnie z limitem LOC `AGENTS.md`).
- [x] Rozszerzyć istniejące struktury/pakiety:
  - `PlayerPosUpdate` (`+ dimension: u8`, `+ is_dead: bool`), `ClientPacket::PlayerMove` (`+ dimension: u8`),
  - `ClientPacket::BlockChange` & `ServerPacket::BlockChange` (`+ dimension: u8`),
  - `ServerPacket::Teleport` (`+ dimension: u8`),
  - `PlayerData` (`+ dimension: u8`, `+ gamemode: u8`),
  - `MobSyncEntry` (`+ dimension: u8`), `WorldItemEntry` (`+ id: u32`, `+ dimension: u8`), `ArrowEntry` (`+ id: u32`, `+ dimension: u8`), `PrimedTntEntry` (`+ dimension: u8`),
  - `ServerPacket::LoginSuccess` rozszerzony o `gamemode`, `permission_level`, `allow_fly`, `view_distance`, `dimension` *(tymczasowo zachowane `seed` i `modified_blocks` do Fazy 2, aby testy pozostały zielone)*.
- [x] Pakiety `mob_authority` (`ClientPacket::MobSnapshot`, `ClientPacket::WorldSnapshot`, `ServerPacket::MobAuthority`, `ServerPacket::MobAttack`, `ServerPacket::MobSpawn`) oznaczone komentarzem do usunięcia w Fazie 5.
- [x] Dodać nowe pakiety `ClientPacket`: `ViewDistance`, `PortalIgniteRequest`, `PlayerRespawn`, `ShootArrow`, `PickupArrow`, `DropItem`, `PickupItem`, `ContainerUpdate`, `InteractBlock`.
- [x] Dodać nowe pakiety `ServerPacket`: `PlayerPermissions`, `GrantItem`, `PlayerCommandEffect`, `ChunkData`, `ChunkUnload`, `PortalSync`, `PortalAdded`, `PortalRemoved`, `PlayerState`, `ArrowSync`, `ArrowHitPlayer`, `ItemSync`, `WorldEvent`, `ContainerSync`, `WeatherSync`, `TntSync` (z limitami `MAX_SYNCED_PORTALS`, `MAX_COMPRESSED_CHUNK_BYTES`).
- [x] Dodać fallback migracyjny `v4 -> v5` w `load_player_data` (`src/features/net/server/config.rs`), aby istniejące pliki `playerdata/*.dat` (np. na `rustcraft-anarchy-s1`) wczytywały się bez utraty ekwipunku.
- [x] Dodać `Biome::to_u8` / `from_u8` (`src/features/world/biome.rs`) oraz `pub biomes: Arc<[u8; 256]>` w `Chunk` (`src/features/world/chunk.rs`), wypełniane w `Chunk::generate` i `codec.rs`.
- [x] Przełączyć `World::get_biome_at` (`blocks_access.rs`), `ChunkNeighborCache::biome_at_cached` (`meshing/cache.rs`) i `vitals.rs` na odczyt biomów z `chunk.biomes` zamiast `self.seed` (z fallbackiem poza załadowanymi chunkami).
- [x] Zaktualizować testy roundtrip w `src/features/net/protocol/tests.rs` oraz dodać test migracji `v4 -> v5` w `tests_a.rs` i zweryfikować `cargo test --lib` (312/312 OK).

### Faza 1: Szkielet `ServerCore` + System permisji i blokada Creative/Fly (Błąd #1)
- [x] Utworzyć `src/features/server/permissions.rs`: `PermissionLevel(0..=4)` (`0=Player`, `1=Moderator`, `2=GameMaster`, `3=Admin`, `4=Owner`), `OpsStore` kompatybilny z `ops.txt` (`nick` oraz `nick:level`), walidacja uprawnień komend.
- [x] Rozszerzyć `ServerConfig` (`server.properties`) o: `force-gamemode=false`, `op-permission-level=4`, `allow-spawn-command=false`, `level-name=world`, `auto-save-interval-secs=60`, `skeleton-arrows-pickup=true`, `arrow-despawn-seconds=30.0`.
- [x] Egzekwować autorytatywne `gamemode`, `permission_level`, `allow_fly` na serwerze (`ServerPlayer`); ignorować `data.gamemode` przysyłane przez klienta w `ClientPacket::PlayerData`; walidować `ClientPacket::SpawnMob`.
- [x] Utworzyć `src/features/server/{core.rs,command_parse.rs,commands.rs,commands_admin.rs,commands_effects.rs}`: pełna obsługa komend czatu i konsoli (`/gamemode`, `/fly`, `/give`, `/tp`, `/time`, `/weather`, `/heal`, `/kill`, `/clear`, `/effect`, `/spawn`, `/spawnmob`, `/kick`, `/op`, `/deop`, `/perms`, `/seed`, `/list`, `/tell`, `/tps`, `/save-all`, `/help`), z natychmiastową wysyłką `PlayerPermissions`.
- [x] Klient (`src/app/gameplay/chat_shortcuts.rs`): w multiplayerze wszystkie komendy `/` (poza lokalno-wizualnymi `/reloadchunks`, `/clear chat`, `/debug`, `/mobs`) wysyłać na serwer; usunięty błędny warunek `!self.is_hosting_multiplayer` przy `/kick`.
- [x] Klient (`src/app/gameplay/movement.rs` i `src/app/menus/pause.rs`):
  - `Action::ToggleGamemode`: przy `permission_level >= 2` wysyła `/gamemode ...` na serwer; przy `< 2` blokuje z komunikatem.
  - `Action::ToggleFly`, double-tap `Jump` i przycisk `Toggle Fly Mode` w Pause Menu: dozwolone wyłącznie gdy `gamemode == Creative || allow_fly`.
- [x] Klient (`net_sync.rs`, `multiplayer/menu.rs`, `net/client/`): obsłużyć `PlayerPermissions`, `GrantItem`, `PlayerCommandEffect`, `WeatherSync` (wymusić `fly_mode = false` przy przejściu na `Survival` bez `allow_fly`).

### Faza 2: `ServerWorld`, Chunk Streaming i Persystencja (Błąd #4)
- [x] Utworzyć `src/features/server/world_store.rs`: `ServerWorld` (Overworld + Rether `ServerChunk { chunk, dirty_disk, compressed_cache, last_used_tick }`), pula wątków generacji (`worker_thread_count(2, 4, 1)` lub budżet synchroniczny na WASM).
- [x] Zaimplementować `WorldPersistence::Directory("world")` (`src/features/server/persistence.rs`): zapis/odczyt `world/level.dat` (`RCWORLD1`) oraz zmodyfikowanych chunków `overworld/c.<cx>.<cz>.rc` i `rether/c.<cx>.<cz>.rc` (`RCCHK1` + `flate2`, zapis atomowy `.rc.tmp` + `rename`, auto-save co 60s, `save-all`, zapis przy `stop`, wyładowywanie nieużywanych chunków z RAM).
- [x] Zaimplementować `WorldPersistence::SaveSlot(u8)` zgodny z formatem `RUSTCRAFT9` (`rustcraft_world_XX.bin`) dla Singleplayera.
- [x] Utworzyć `src/features/server/chunk_stream.rs`: per-gracz `loaded_chunks`, streaming `ChunkData`/`ChunkUnload` (TCP: `flate2`, max 12/tick/klient, sortowane od najbliższych; Local: zero-copy `LocalChunkArc`), `ChunkUnload` (histereza `+2`), broadcast `BlockChange` tylko do graczy mających dany chunk, walidacja zasięgu `<= 12` bloków; usunięto `seed` i `modified_blocks` z `ServerPacket::LoginSuccess`.
- [x] Dodać tryb `World::new_client()` (`is_remote_world = true`, bez wątków `chunk_gen_*`) w `src/features/world/streaming.rs` i `blocks_access.rs` (`apply_network_chunk`, `apply_local_chunk_arc`, `unload_network_chunk`, `set_network_block_in_dimension`; `set_network_block` nigdy nie generuje chunka lokalnie).
- [x] W `src/app/gameplay/movement.rs`: wstrzymać grawitację (`vertical_velocity = 0.0`) i void damage, dopóki chunk pod stopami gracza nie został dostarczony przez serwer.

### Faza 3: Portale i Wymiary w `ServerCore` (Błąd #2)
- [x] Utworzyć `src/features/server/portals.rs`: obsługa `PortalIgniteRequest` (walidacja wymiaru, żywego gracza, zasięgu `<= 10.0`, wykrycie ramki, załadowanie chunków w `other_dim`, 1:8 linking + spirala kolizji, budowa ramki i platformy w `other_dim`, broadcast `BlockChange` + `PortalAdded` do wszystkich).
- [x] W obsłudze `BlockChange` na serwerze: po zniszczeniu `Obsidian` wywołać `invalidate_portals_touching` -> zniszczyć ramkę w `other_dim`, rozesłać `BlockChange` + `PortalRemoved`.
- [x] Przy logowaniu wysyłać `ServerPacket::PortalSync { portals }`; w `chunk_stream.rs` automatycznie pre-streamować chunki `other_dim` (promień 3) wokół portali w odległości `<= 48` bloków od gracza.
- [x] Klient (`world_interact.rs`, `movement.rs`, `net_sync.rs`, `blocks_access.rs`, `session.rs`): wysyłać `PortalIgniteRequest`, wysyłać natychmiast `PlayerMove` z nowym `dimension` po przejściu przez portal, obsłużyć `PortalSync`/`PortalAdded`/`PortalRemoved` i wielowymiarowe `BlockChanged`/`Teleport`, pominąć lokalne `invalidate_portals_touching` gdy `is_remote_world`.

### Faza 4: Stan śmierci i Respawn w `ServerCore` (Błąd #3)
- [x] Dodać `is_dead: bool` do `ServerPlayer` i `RemotePlayer`.
- [x] Obsłużyć `ClientPacket::PlayerDeath` (jednorazowy broadcast `PlayerState { is_dead: true }` + komunikat na czacie) oraz `ClientPacket::PlayerRespawn` (`is_dead = false`, `dimension = Overworld`, łóżko jeśli nadal jest `BlockId::Bed` lub `spawn_pos`, `Teleport` + broadcast `PlayerState { is_dead: false }` + nowa pozycja).
- [x] Zablokować na serwerze ruch/akcje/ataki od martwego gracza oraz `AttackPlayer` wymierzone w martwego gracza; uwzględnić `is_dead` w `existing_positions` dla late-joinerów; przy reconnect z `health <= 0.0` bezpiecznie przywrócić HP na spawnie.
- [x] Ukryć `RemotePlayer` gdy `rp.is_dead || rp.dimension != active_dimension` we wszystkich miejscach:
  - `src/app/gameplay/render_scene.rs` (Software 3D + `direct_gpu_3d` nametag),
  - `src/platform/vita/gxm/render_dynamic.rs`,
  - `src/platform/web/webgl/passes.rs`,
  - `src/app/multiplayer/session.rs` (`raycast_remote_player`),
  - `src/app/gameplay/vitals.rs` (kolizja player-to-player).
- [x] Zespawnować `spawn_mob_death_poof(rp.pos)` przy przejściu `is_dead: false -> true`.
- [x] Poprawić `src/app/menus/overlays.rs`: zachować `server_spawn_pos` osobno od `world.player_position`; „Respawn” wysyła `PlayerRespawn`; „Title Screen”/ESC w MP rozłącza sesję sieciową bez nadpisywania lokalnego slotu zapisu.

### Faza 5: Pełna symulacja świata, mobów, itemów i strzał w `ServerCore` (Błąd #5 + usunięcie `mob_authority_id`)
- [x] Utworzyć `src/features/server/simulation.rs` (+ `sim_blocks.rs`, `sim_interact.rs`): przenieść `advance_time`, `simulate_materials`, `tick_farming`, `update_primed_tnts` + eksplozje, `update_ruststone`, `update_furnaces`, `update_weather` + pioruny, oraz autorytatywną obsługę skrzyń/pieców/drzwi/dźwigni/przycisków/łóżek do `ServerCore::tick(dt)`.
- [x] Utworzyć `src/features/server/entities.rs` (+ `entities_tick.rs`, `entities_arrows.rs`):
  - Przenieść `MobManager` (Overworld + Rether) do `ServerCore` i **całkowicie usunąć `mob_authority_id`**.
  - Zaimplementować `ServerItemEntity` (unikalne `id`, fizyka, spalanie w lawie, despawn 300s, atomowe `PickupItem` -> `GrantItem`).
  - Zaimplementować `ServerArrow` (unikalne `id`, balistyka 20 TPS na `ServerWorld`, trafienie żywego gracza -> `ArrowHitPlayer`, trafienie moba -> bezpośrednie obrażenia, odklejanie po wykopaniu bloku, atomowe `PickupArrow` respektujące `skeleton-arrows-pickup`, despawn po `arrow_despawn_seconds` / `60s`).
- [x] Zaktualizować klienta (`interact.rs`, `projectiles.rs`, `net_sync.rs`, `net_sync_events.rs`, `entities/item.rs`): dodać `id: u32` do `ArrowEntity` i `ItemEntity`, wysyłać `ShootArrow` / `PickupArrow` / `DropItem` / `PickupItem`, obsłużyć `ArrowSync`, `ArrowHitPlayer`, `ItemSync`, `WorldEvent`, `WeatherSync`, `TntSync`, `ContainerSync`.

### Faza 6: Przepięcie Singleplayera na `LocalInProcess(ServerCore)` + ujednolicenie Host LAN/Relay
- [x] Wprowadzić `ActiveSession` (`ActiveSessionMode` / `local_session`) w `src/app/{types.rs,mod.rs,session_bridge.rs}`.
- [x] Przepiąć `create_world.rs`, `saves.rs` i `pause.rs` (`WorldLoadResult::Success`) na uruchamianie `ServerCore` w trybie `LocalInProcess` (`LocalServerSession`, zero-copy `Arc` chunków, `permission_level = 4`, zgodność zapisu `RUSTCRAFT9` via `sync_into_world_for_save`).
- [x] Zapewnić wstrzymywanie `local_session.tick(dt)` w `GameState::Paused` gdy gra tylko lokalny gracz (pętla pauzy nie tickuje `sync_playing_network`).
- [x] Przepiąć „Host Multiplayer (LAN/Relay)” (`start_host_multiplayer` / `stop_host_multiplayer`) z zachowaniem spójnego przekazania/przywrócenia stanu `LocalServerSession` i `ServerCore`.
- [x] Przekierować akcje gameplayu (`interact.rs`, `mining.rs`, `world_interact.rs`, `projectiles.rs`, `simulation.rs`, `chat_shortcuts.rs`, `movement.rs`, `chest_furnace.rs`) na zunifikowaną ścieżkę `session_bridge` (z zachowaniem fallbacku dla `autotest`/testów jednostkowych).

### Faza 7: Autorytatywny ekwipunek, crafting, zużycie przedmiotów i kontenery w `ServerCore` (Anti-Inventory/Item Spoof)
- [x] Przenieść pełny stan `Inventory` (`hotbar`, `main`, `armor`, `offhand`, `selected_hotbar_slot`) do `ServerPlayer` w `ServerCore` (wczytywany wyłącznie z dysku `playerdata/*.dat` / zapisu SP, **nigdy** nadpisywany surowym pakietem `ClientPacket::PlayerData` od klienta).
- [x] Zastąpić klientowy zapis ekwipunku lekkimi żądaniami intencji w protokole (`SelectHotbarSlot`, `InventoryAction` / `CraftRecipe` / `ContainerAction`) oraz autorytatywnym pakietem zwrotnym `ServerPacket::InventorySync` przy rozbieżności lub zmianie stanu na serwerze.
- [x] **Stawianie i kopanie bloków (`BlockChange` / `StartMining`):**
  - Stawianie bloku w `Survival` weryfikuje, że gracz faktycznie trzyma ten blok w wybranym slocie hotbara (lub offhand) i **atomowo odejmuje 1 szt.** na serwerze (w razie odrzucenia odsyła korektę `BlockChange` + `InventorySync`).
  - Kopanie w `Survival` weryfikuje minimalny czas kopania bloku (`StartMining { pos }` -> `BlockChange { Air }`) na podstawie twardości bloku i **serwerowego** narzędzia w ręce (blokada instamine i spoofingu kilofa) oraz zużywa wytrzymałość narzędzia po stronie serwera.
- [x] **`DropItem`, `ShootArrow`, `PortalIgniteRequest` i wędka:**
  - `DropItem` zrzuca wyłącznie przedmiot fizycznie obecny w aktywnym slocie serwerowego ekwipunku gracza (usunięcie dowolnego `block: u8` wybieranego przez klienta).
  - Łowienie wędką (`UseItem` / spławik) losuje i spawnuje złowiony przedmiot wyłącznie po stronie `ServerCore` (brak spawnowania ryby/łupu pakietem `DropItem` z klienta).
  - `ShootArrow` w `Survival` wymaga `BlockId::Bow` w ręce i odejmuje `1x BlockId::Arrow` z serwerowego ekwipunku oraz wylicza/ogranicza prędkość (`<= 36.0`) i obrażenia (`<= 11.5`) na podstawie czasu naciągu łuku liczonego na serwerze.
  - `PortalIgniteRequest` i podpalanie TNT w `Survival` wymagają `FlintAndSteel` w ręce na serwerze (ze zużyciem durability).
- [x] **Bezpieczne transakcje skrzyń i pieców (`ContainerAction` zamiast surowego `ContainerUpdate`):**
  - Zlikwidować możliwość nadpisania skrzyni/pieca dowolnym snapshotem od klienta; każda operacja przenosi wyłącznie realnie istniejące przedmioty między `ServerPlayer.inventory` a `core.sim.chests`/`furnaces` (zasada zachowania masy przedmiotów — zero duplikacji i wyczarowywania itemów).

### Faza 8: Autorytatywne zdrowie, głód, śmierć i walka w `ServerCore` (Anti-GodMode & Anti-Combat Spoof)
- [x] Przenieść `health`, `max_health`, `hunger`, `saturation`, `exhaustion`, `air`, `invulnerability_timer`, `attack_cooldown` do `ServerPlayer` i synchronizować je do klienta pakietem `ServerPacket::PlayerVitalsSync` (klient nie może już zignorować `PlayerHurt` ani nadpisać `health = 20.0`).
- [x] **Serwerowa śmierć i zrzut ekwipunku:** gdy `health <= 0.0` na serwerze (od PvP, moba, strzały, wybuchu TNT/Reapera, pioruna, upadku, lawy, utonięcia, głodu lub `/kill`), `ServerCore` sam ustawia `is_dead = true`, wyrzuca zawartość serwerowego ekwipunku gracza jako `ServerItemEntity` (w `Survival`), czyści ekwipunek i rozgłasza `PlayerState { is_dead: true }` (usunięcie zaufania do `ClientPacket::PlayerDeath`).
- [x] **Serwerowa kalkulacja obrażeń walki (`AttackPlayer` / `AttackMob`):**
  - [x] Usunąć/zignorować pole `damage` przysyłane przez klienta w `AttackPlayer` i `AttackMob`.
  - [x] Wyliczać obrażenia na serwerze z aktualnie trzymanej broni w `ServerPlayer.inventory`, egzekwować cooldown ataku, i-frames (`0.45s`), zasięg (`<= 4.5` bloku), **raycast linii wzroku (LOS)** na `ServerWorld` (brak bicia przez ściany!) oraz redukcję obrażeń z serwerowego pancerza (`armor`) i bloku tarczą (`Shield`).
- [x] **Serwerowe obrażenia środowiskowe i jedzenie:**
  - [x] Śledzić na `ServerWorld` dystans spadania (fall damage), kontakt z `Lava`, wypadnięcie do voidu (`y < -16`), powietrze pod wodą (`Water` na wysokości oczu) oraz regenerację/głód.
  - [x] Jedzenie (`ConsumeItem`) walidować i rozliczać po stronie `ServerCore` (odejmowanie jedzenia z ekwipunku + wzrost `hunger`/`saturation`).

### Faza 9: Walidacja ruchu (Anti-Fly/Speed/NoClip), przejść wymiarów i ochrona protokołu / kont OP
- [x] **Autorytatywna zmiana wymiaru (Anti-Dimension Spoof):** zablokować zmianę `dimension` w `ClientPacket::PlayerMove`; zmiana wymiaru następuje wyłącznie na serwerze po wejściu `ServerPlayer` w aktywną ramkę zarejestrowanego `PortalLink` (1:8 przelicznik + `ServerPacket::Teleport`) albo po `/tp` / `PlayerRespawn`.
- [x] **Walidacja prędkości i teleportacji (Anti-Speed / Anti-Teleport):** ograniczyć maksymalne przemieszczenie poziome i pionowe na sekundę w `PlayerMove` (z uwzględnieniem sprintu, `JumpBoost`, serwerowego impulsu `knockback` oraz `allow_fly || gamemode == Creative`); przy przekroczeniu limitu cofać gracza pakietem `ServerPacket::Teleport` (rubber-band).
- [x] **Anti-Fly i Anti-NoClip w `Survival`:**
  - [x] Gdy `gamemode == Survival && !allow_fly`, zliczać czas unoszenia/wznoszenia bez podparcia (`!box_collides`, brak `Water`/`Lava`/`Ladder` wokół AABB gracza) — po przekroczeniu progu (~1.5s) cofać gracza na ostatnią bezpieczną pozycję (lub rozłączać przy recydywie).
  - [x] Sprawdzać kolizję AABB docelowej pozycji `PlayerMove` z pełnymi solidnymi blokami w załadowanych chunkach `ServerWorld` (blokada przechodzenia przez ściany — NoClip).
- [x] **Ochrona kont OP i twarde limity sieciowe (`net/server/`):**
  - [x] Dodać opcjonalne hasło/sekret administratora `op-password` w `server.properties` i komendę `/auth <hasło>` — dopóki gracz po TCP nie uwierzytelni sesji (poza lokalnym `LocalServerSession` / hostem loopback), wpis w `ops.txt` nie aktywuje uprawnień `PermissionLevel >= 1` (ochrona przed podszyciem się pod nick admina na publicznym serwerze anarchy).
  - [x] Dodać rate-limiting pakietów/sekundę na połączenie, limit wiadomości czatu (cooldown + sanityzacja znaków kontrolnych i długości `<= 256`), timeout nieuwierzytelnionego połączenia TCP (`5s` na `Handshake`) oraz limit połączeń na IP.

### Faza 10: Testy bezpieczeństwa (`tests_anti_spoof`), testy integracyjne E2E, weryfikacja wszystkich targetów i `AGENTS.md`
- [x] Dodać testy bezpieczeństwa i integracyjne w istniejących zestawach (`inventory_tests.rs`, testy `client_io.rs`/`runner.rs`, `tests_a.rs`–`tests_d.rs`), obejmujące:
  - [x] podrobiony ekwipunek / stawianie bloków bez itemu / wyczarowanie itemów w skrzyni / instamine bez kilofa,
  - [x] `AttackPlayer { damage: 9999 }` i bicia przez ścianę,
  - [x] fałszywą śmierć klienta i serwerowe obrażenia/zrzut ekwipunku,
  - [x] fly-hack, teleport-hack, NoClip i fałszywy `dimension: 1` w `PlayerMove` (rubber-band `Teleport`),
  - [x] podszycie się pod nick OP bez `/auth` oraz flood czatu/pakietów.
- [x] Zweryfikować kompilację i testy na wszystkich targetach z `AGENTS.md`:
  - [x] `cargo check --all-targets`
  - [x] `cargo test --lib`
  - [x] `cargo test --bin rustcraft-server`
  - [x] `cargo check --target x86_64-pc-windows-gnu --all-targets`
  - [x] `VITASDK=/usr/local/vitasdk RUSTC_BOOTSTRAP=1 RUSTFLAGS="-C target-cpu=cortex-a9" cargo check --target armv7-sony-vita-newlibeabihf -Z build-std=std,panic_abort --bin rustcraft`
  - [x] `cargo check --target aarch64-linux-android --lib`
  - [x] `cargo check --target wasm32-unknown-unknown --lib`
  - [x] `cargo test graphics::gpu::tests::test_vulkan_context_texture_array_creation`
- [x] Sprawdzić mapę `src/` w `AGENTS.md`; obejmuje już `block_drops.rs` oraz moduły dodane w Fazach 7–9.

---

## Otwarte decyzje do potwierdzenia przed wdrożeniem

Zatwierdzono domyślne ustawienia planu:
1. **Podnoszenie strzał szkieleta (Błąd #5):** `skeleton-arrows-pickup=true` w `server.properties` + despawn po 30s (`arrow-despawn-seconds=30.0`).
2. **Komenda `/spawn` dla zwykłego gracza (Błąd #1):** `allow-spawn-command=false` (wyłączone dla zwykłych graczy, dostępne dla OP).
3. **Persystencja serwera dedykowanego (Błąd #4):** katalog `world/` (`world/level.dat`, `world/overworld/c.*.rc`, `world/rether/c.*.rc`) w `WorkingDirectory` serwera, przy zachowaniu `rustcraft_world_XX.bin` (`RUSTCRAFT9`) dla Singleplayera.

*(Uwaga poboczna: w `install_anarchy_s1_service.sh` w linii 20 nadal jest literówka `RELAY_ADDRESS=cc"relay.rustcraft.dsh.yt:26657"`.)*

---

## Dziennik postępu (aktualizowany na bieżąco przez model)

- **2026-12-03 (Fazy 8–10, commit `a644583`):** Ukończono autorytatywne vitals, obrażenia, śmierć/drop ekwipunku i walkę w `ServerCore`; dodano synchronizację `PlayerVitalsSync`, walidację ruchu/AABB, prędkości i przejść przez portale, korektę pozycji, Jump Boost po stronie serwera, uwierzytelnianie OP przez `/auth`, limity pakietów/czatu/handshake/połączeń oraz testy anty-spoof i E2E w istniejących modułach testowych. Kluczowe pliki: `src/features/server/{core.rs,player_state.rs,commands_effects.rs}`, `src/features/net/protocol/{types.rs,codec.rs}`, `src/features/net/server/{client_io.rs,config.rs,runner.rs,tests_a.rs,tests_b.rs,tests_c.rs,tests_d.rs}`, `src/app/gameplay/{net_sync.rs,net_sync_events.rs,vitals.rs}` i `src/features/server/inventory_tests.rs`. Zaktualizowano testy sieciowe do autorytatywnego `/kill` i teleportacji serwerowej oraz sprawdzono mapę `src/` w `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**365 passed**), `cargo test --bin rustcraft-server` (**3 passed**), targety Windows/Android/WASM/PS Vita oraz test GPU Vulkan (**1 passed**). `cargo fmt -- --check` nadal zgłasza istniejące różnice formatowania w wielu plikach repozytorium (m.in. `build.rs`); nie uruchamiano formatowania globalnego.
- **2026-12-03 (Faza 7):** Wdrożono autorytatywny ekwipunek, crafting i walidację akcji w `ServerCore`: dodano `InventorySnapshot`, `ContainerAction` (`0x16`), `SelectHotbarSlot` (`0x18`), `StartMining` (`0x19`), `CraftRecipe` (`0x1A`), `InteractMob` (`0x1B`), `VillagerTrade` (`0x1C`), `FishingAction` (`0x1D`), `ConsumeHeldItem` (`0x1E`) i `ServerPacket::InventorySync` (`0xA5`) w `src/features/net/protocol/`. Przeniesiono pełne `Inventory` do `ServerPlayer` (`src/features/server/{inventory_auth.rs,inventory_containers.rs,inventory_use.rs,inventory_actions.rs,core.rs,chunk_stream.rs,entities.rs,entities_arrows.rs,portals.rs,sim_interact.rs}`): zasada zachowania masy przedmiotów dla `PlayerData` i `ContainerAction` (z blokadą wkładania itemów w slot wynikowy pieca), autorytatywne receptury (`RecipeBook`), ochrona przed instamine i nieposiadanym stawianiem bloków, weryfikacja `Bow`/`Arrow`, `FlintAndSteel`, strzyżenia/barwienia/karmienia mobów, handlu z osadnikami, wędkowania i jedzenia oraz wsparcie `Inventory::add_stack` z zachowaniem trwałości narzędzi (`player/inventory/ops.rs`). Przepięto `LocalServerSession`, `NetworkClient`, `net/server/` oraz klienta (`session_bridge.rs`, `net_sync.rs`, `mining.rs`, `interact.rs`, `world_interact.rs`, `containers/{inventory.rs,chest_furnace.rs,villager.rs}`). Dodano testy anti-spoof w `inventory_tests.rs` i zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**340 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 8**.
- **2026-12-03 (Hotfix `edf49ff` + rozszerzenie planu):** Dodano autorytatywne dropy z bloków w `src/features/server/block_drops.rs` oraz ucięcie `DropItem.count` od klienta do 1 (`edf49ff`). Dopisano Fazy 7–10 (pełny serwerowy ekwipunek, zdrowie/walka, walidacja ruchu/portali, `/auth` dla OP, rate-limiting i testy anti-spoof) do zatwierdzenia przez użytkownika przed implementacją.
- **2026-12-03 (Faza 6):** Wdrożono `LocalServerSession` (`src/features/server/local_session.rs`) uruchamiający `ServerCore` in-process dla Singleplayera z zero-copy `LocalSessionEvent::ChunkArc` (`Arc<Vec<u8>>` / `Arc<[u8; 256]>`), hydratacją `ServerWorld::hydrate_from_loaded_world` (`world_store.rs`) oraz synchronizacją powrotną `sync_into_world_for_save` kompatybilną z `RUSTCRAFT9`. Dodano `ActiveSessionMode` (`types.rs`) i zunifikowany mostek `src/app/session_bridge.rs` spinający SP (`LocalServerSession`) i MP (`NetworkClient`). Przepięto ładowanie/tworzenie świata, pauzę (brak `tick` przy `GameState::Paused`), zapis, śmierć/respawn oraz Host LAN/Relay (`create_world.rs`, `saves.rs`, `pause.rs`, `progress.rs`, `overlays.rs`, `session.rs`) i przekierowano akcje w `gameplay/{net_sync.rs,interact.rs,mining.rs,projectiles.rs,simulation.rs,world_interact.rs,chat_shortcuts.rs,movement.rs}` oraz `containers/chest_furnace.rs` (z fallbackiem dla `autotest`/testów jednostkowych). Zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**334 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 7**.
- **2026-12-03 (Faza 5):** Całkowicie usunięto `mob_authority_id`, `ClientPacket::{MobSnapshot, WorldSnapshot}` oraz `ServerPacket::{MobAuthority, WorldSnapshot, MobAttack, MobSpawn}` (`net/protocol/`, `net/server/`, `net/client/`, `app/gameplay/net_sync.rs`). Utworzono `MobWorldView` (`entities/mob/`) i dodano `id: u32` w `ItemEntity`/`ArrowEntity` (`entities/item.rs`). W `ServerCore` wdrożono pełną autorytatywną symulację świata i encji w `src/features/server/{entities.rs,entities_tick.rs,entities_arrows.rs,simulation.rs,sim_blocks.rs,sim_interact.rs,entity_tests.rs}` (moby Overworld+Rether, balistyka strzał 20 TPS z odklejaniem po wykopaniu bloku i `skeleton_arrows_pickup`/`arrow_despawn_seconds`, itemy z magnesem/lawą i atomowym podnoszeniem, TNT+eksplozje, ruststone, piasek/płyny, pogoda/pioruny, skrzynie/piece/łóżka/drzwi). Zaktualizowano cienkiego klienta w `src/app/gameplay/{interact.rs,world_interact.rs,mining.rs,projectiles.rs,simulation.rs,net_sync.rs,net_sync_events.rs}` i `src/app/containers/chest_furnace.rs` oraz dodano testy jednostkowe i E2E (`entity_tests.rs`, `tests_a.rs`, `tests_b.rs`, `tests_d.rs`). Zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**331 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 6**.
- **2026-12-02 (Faza 4):** Utworzono `src/features/server/player_state.rs` (idempotentna obsługa `PlayerDeath` z komunikatem i `PlayerState`, respawn w Overworld z łóżkiem lub `spawn_pos`, testy jednostkowe), dodano blokady akcji/ruchu/PvP dla martwych graczy oraz recovery przy reconnect z `health <= 0.0` (`chunk_stream.rs`, `net/server/{client_io.rs,runner.rs,dispatch.rs}`). Po stronie klienta dodano obsługę `PlayerState`/`send_player_respawn` (`net/client/{state.rs,recv.rs}`), ukryto martwych i międzywymiarowych graczy we wszystkich 7 ścieżkach (`render_scene.rs`, `vita/gxm/render_dynamic.rs`, `web/webgl/passes.rs`, `session.rs`, `vitals.rs`, `simulation.rs`), dodano poof przy śmierci (`net_sync.rs`), zachowano `server_spawn_pos` i naprawiono ekran śmierci w MP (`app/{mod.rs,init.rs}`, `multiplayer/menu.rs`, `menus/overlays.rs`) oraz dodano test E2E `player_death_hides_from_pvp_syncs_to_late_joiner_and_respawns_at_spawn` (`tests_d.rs`). Zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**327 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 5**.
- **2026-12-02 (Faza 3):** Dodano autorytatywną obsługę portali w `src/features/server/{portals.rs,portal_build.rs,portal_tests.rs}` (1:8 linking, spirala kolizji, budowa bezpiecznej platformy/ramki w docelowym wymiarze, niszczenie sparowanego portalu po wykopaniu `Obsidian`), persystencję `portals.dat` (`RCPRT1`) w `persistence.rs`, pre-streaming chunków `other_dim` (promień 3 w zasięgu `<= 48` bloków) w `chunk_stream.rs`, synchronizację `PortalSync`/`PortalAdded`/`PortalRemoved` i wymiarów przy logowaniu/`Teleport`/ruchu/kopaniu (`net/server/{client_io.rs,dispatch.rs}`, `net/client/`, `app/gameplay/{world_interact.rs,movement.rs,net_sync.rs,render_scene.rs}`, `app/multiplayer/session.rs`) oraz test E2E `net/server/tests_d.rs`. Zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**325 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 4**.
- **2026-12-02 (Faza 2):** Dodano wspólny kodek kompresji chunków `encode_chunk_payload`/`decode_chunk_payload` (`world/chunk.rs`), tryb klienta `World::new_client` (`world/{world_state.rs,streaming.rs,blocks_access.rs}`), warstwę persystencji i magazynu świata serwera `src/features/server/{persistence.rs,world_store.rs,chunk_stream.rs}` (183–323 LOC/plik), usunięto `seed` i `modified_blocks` z `ServerPacket::LoginSuccess`, podpięto streaming chunków i walidację zasięgu `BlockChange` w `net/server/`, `net/client/` oraz `app/` (z wstrzymaniem grawitacji/void damage do nadejścia chunka pod stopami). Zaktualizowano `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**322 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 3**.
- **2026-12-02 (Faza 1):** Utworzono `src/features/server/{mod.rs,permissions.rs,core.rs,command_parse.rs,commands.rs,commands_admin.rs,commands_effects.rs}` (13–294 LOC/plik, zero `#[cfg]`, zero TCP), rozszerzono `ServerConfig` (`server.properties`), podpięto `ServerCore` do `src/features/net/server/{client_io.rs,runner.rs,dispatch.rs}` (usunięto `commands_console.rs`) oraz wdrożono blokadę Creative/Fly i obsługę `PlayerPermissions`/`GrantItem`/`PlayerCommandEffect`/`WeatherSync` po stronie klienta (`net/client/`, `app/gameplay/{movement.rs,chat_shortcuts.rs,net_sync.rs}`, `app/menus/pause.rs`, `app/multiplayer/`). Zaktualizowano mapę `src/` w `AGENTS.md`. Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (**318 passed, 0 failed**), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Następny krok: **Faza 2**.
- **2026-12-02 (Faza 0):** Wdrożono protokół binarny v5 (`src/features/net/protocol/{mod.rs,entries.rs,types.rs,codec.rs,snapshot_codec.rs,tests.rs}`), `Biome::to_u8`/`from_u8` oraz `Chunk.biomes` (`biome.rs`, `chunk.rs`, `gen/mod.rs`, `codec.rs`, `blocks_access.rs`, `streaming.rs`, `meshing/{types.rs,cache.rs}`, `vitals.rs`), migrację wsteczną `playerdata` `v4 -> v5` (`net/server/config.rs`) oraz zaktualizowano call-site'y i testy (`net/client/`, `net/server/`, `app/`, `entities/`). Zweryfikowano `cargo check --all-targets`, `cargo test --lib` (312 passed), `x86_64-pc-windows-gnu`, `aarch64-linux-android`, `wasm32-unknown-unknown` i `armv7-sony-vita-newlibeabihf`. Tymczasowo zachowano `seed`/`modified_blocks` w `LoginSuccess` (do Fazy 2) oraz pakiety `mob_authority` (do Fazy 5). Następny krok: **Faza 1**.
