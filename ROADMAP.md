# RustCraft Bugfix & Stabilization Roadmap

> **Policy for AI Agents & Contributors:** Prioritize resolving the open bugs below **before implementing any new features**. Between every change, verify that the code compiles cleanly (`cargo check` on supported targets) and create a `git commit` before moving on to the next item. Mark items `[x]` and note the fixing commit once verified.

---

## P0 — Critical (Server Authority, Core Gameplay & Cross-Platform Blockers)

- [x] **Nether/Rether portal drifts downward when broken and rebuilt:** Fixed in commit `73ff812` by preserving retired destination portal coordinates and exact Y during re-ignition.
- [x] **Tree leaves do not decay automatically:** Fixed in commit `f74f207` by adding server-side unsupported-leaf decay and `BlockChange` broadcasting in `ServerCore`.
- [x] **Water lacks fluid spread levels on the server:** Fixed in commit `f9bdef2` by tracking spread levels in server fluid ticks, adding level-aware spreading/stale-fluid cleanup, and focused tests.
- [x] **Hard to exit Chest UI on Web (WASM):** Fixed in commit `4b58089` with explicit chest/furnace `X` close targets and existing edge-triggered `Esc` close handling.
- [ ] **Remote player models missing on some browsers (WASM):** Other players' models fail to render on certain browsers in the WebAssembly/WebGL backend. *(Audit WebGL shaders, buffer bindings, and dynamic entity passes in `src/platform/web/webgl/`.)*

---

## P1 — High (Android Usability, Multiplayer Smoothness & Server Admin)

- [ ] **Android touch controls eat input when dragging over buttons:** While steering/moving on Android, accidentally sliding a finger onto an on-screen button consumes the input until the finger is lifted. *(Fix multi-touch pointer ID isolation and button hit-testing in `src/platform/android/touch*.rs`.)*
- [ ] **Android audio keeps playing in the background:** Music/soundtrack continues playing after minimizing or switching away from the app on Android. *(Pause/mute audio output on Android `onPause` and resume on `onResume` in `src/platform/android/lifecycle.rs` and audio backend.)*
- [ ] **Android does not render at native resolution:** The Android build renders below the device's native display resolution instead of matching the native `ANativeWindow` surface dimensions. *(Audit surface sizing and framebuffer scaling in `src/platform/android/` and renderer init.)*
- [ ] **Android chest lid jumps vertically with the player:** When jumping on Android, the chest top/lid appears to jump along with the player's vertical movement (likely camera/view-matrix or entity transform bug in chest model rendering).
- [ ] **Mobs stutter due to missing network interpolation:** Mobs move choppily because incoming server `MobSnapshot` updates snap positions directly instead of interpolating smoothly between snapshots on the client.
- [ ] **Missing/undiscoverable OP list file (`ops.txt`) on dedicated server:** Although `OpsStore::load_file("ops.txt", ...)` exists, the server should automatically create a default `ops.txt` (with format comments, e.g. `nickname` or `nickname:4`) on startup if absent and log its path clearly so server admins can easily grant themselves OP.

---

## P2 — Medium (UI Layout, Input Ergonomics & World Generation)

- [ ] **Graphics settings UI overflows and overlaps:** Too many options in the graphics settings screen cause poor scaling and make the top button overlap the settings category buttons. *(Fix responsive layout / scrolling in `src/features/ui/menus/settings.rs`.)*
- [ ] **Poor keyboard & mouse support on Android:** Physical keyboard and mouse support on Android needs improvement; using a physical keyboard should automatically hide/replace the virtual touch controls overlay.
- [ ] **Generic death messages in chat ("died"):** Player death broadcasts only print a generic `died` message instead of reporting the actual cause of death (fall, lava, drowning, mob, PvP, explosion, etc.).
- [ ] **Server list does not display ping (ms):** The multiplayer server list should measure and display latency (`ms`) for each listed server.
- [ ] **Ruin structures spawn too frequently:** Procedural ruins generate at an excessively high rate across chunks; reduce spawn probability/spacing in world generation (`src/features/world/`).

---

## P3 — Polish (UI Visual Clarity)

- [ ] **Inventory block thumbnails are less detailed than hotbar icons:** Block previews inside the inventory grid render with lower detail than the same items on the hotbar; unify icon rendering quality.
- [ ] **UI block icons are too low-detail to distinguish blocks:** Upgrade block/item icons across all UI screens (inventory, hotbar, chests, crafting, creative catalog) so each block is crisp and immediately recognizable.
