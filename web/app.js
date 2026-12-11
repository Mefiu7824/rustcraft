// RustCraft WASM Frontend Glue: Chrome/Firefox Pointer Lock, Auto-Fullscreen, Audio, Gamepad, and IndexedDB Storage.
import init, {
  WebGame,
  deliver_wasm_generated_chunk,
  deliver_wasm_meshed_chunk,
  drain_pending_wasm_gen_jobs,
  get_storage_file_bytes,
  get_storage_file_modified_secs,
  has_pending_storage_ops,
  preload_storage_file,
  set_wasm_workers_enabled,
  take_next_storage_op,
  take_next_wasm_mesh_job,
} from './pkg/rustcraft.js';
import { initGamepadListeners, pollGamepads, triggerRumble } from './gamepad.js';
import { WebAudioPlayer } from './audio.js';
import { WebMusicPlayer } from './music.js';
import { WebStorageBridge } from './storage.js';

// Status bitflags matching `src/platform/web/mod.rs`
const FLAG_PLAYING = 1 << 0;
const FLAG_CAPTURE_MOUSE = 1 << 1;
const FLAG_RELEASE_MOUSE = 1 << 2;
const FLAG_TOGGLE_FULLSCREEN = 1 << 3;
const FLAG_QUIT_REQUESTED = 1 << 4;
const FLAG_CHAT_OPEN = 1 << 5;
const FLAG_TEXT_INPUT_ACTIVE = 1 << 6;
const FLAG_GAMEPAD_ACTIVE = 1 << 7;
const FLAG_CURSOR_HIDDEN = 1 << 8;
const FLAG_HAS_RUMBLE = 1 << 9;

const AUTO_FULLSCREEN_STORAGE_KEY = 'rustcraft_auto_fullscreen';
const WEB_WARNING_DISMISSED_KEY = 'rustcraft_web_warning_v1';
const LOCK_KEYBOARD_KEYS = [
  'Escape',
  'ControlLeft',
  'ControlRight',
  'KeyW',
  'KeyA',
  'KeyS',
  'KeyD',
  'KeyQ',
  'KeyR',
  'KeyT',
  'KeyN',
  'KeyE',
  'KeyF',
  'KeyG',
  'KeyP',
  'KeyM',
  'KeyJ',
  'KeyC',
  'Tab',
  'F1',
  'F2',
  'F3',
  'F4',
  'F5',
  'F11',
];

const canvas = document.getElementById('game-canvas');
const canvasContainer = document.getElementById('canvas-container');
const loadingOverlay = document.getElementById('loading-overlay');
const pointerlockPrompt = document.getElementById('pointerlock-prompt');
const pointerlockSubtext = document.getElementById('pointerlock-subtext');
const toastBanner = document.getElementById('toast-banner');
const rendererSubtitle = document.getElementById('renderer-subtitle');
const fpsText = document.getElementById('fps-text');
const fullscreenBtn = document.getElementById('fullscreen-btn');
const autoFullscreenToggle = document.getElementById('auto-fullscreen-toggle');
const muteBtn = document.getElementById('mute-btn');
const embedControls = document.getElementById('embed-controls');
const embedBtn = document.getElementById('embed-btn');
const embedModal = document.getElementById('embed-modal');
const embedCloseBtn = document.getElementById('embed-close-btn');
const embedOptAutofullscreen = document.getElementById('embed-opt-autofullscreen');
const embedOptControls = document.getElementById('embed-opt-controls');
const embedOptMuted = document.getElementById('embed-opt-muted');
const embedCodeTextarea = document.getElementById('embed-code');
const embedCopyBtn = document.getElementById('embed-copy-btn');
const embedPreviewLink = document.getElementById('embed-preview-link');
const warningBtn = document.getElementById('warning-btn');
const warningModal = document.getElementById('warning-modal');
const warningCloseBtn = document.getElementById('warning-close-btn');
const warningDontShow = document.getElementById('warning-dont-show');
const warningAcceptBtn = document.getElementById('warning-accept-btn');
const quitModal = document.getElementById('quit-modal');
const quitModalTitle = document.getElementById('quit-modal-title');
const quitModalDesc = document.getElementById('quit-modal-desc');
const quitCloseBtn = document.getElementById('quit-close-btn');
const quitCancelBtn = document.getElementById('quit-cancel-btn');
const quitConfirmBtn = document.getElementById('quit-confirm-btn');
const quitClosedOverlay = document.getElementById('quit-closed-overlay');
const quitClosedTitle = document.getElementById('quit-closed-title');
const quitClosedDesc = document.getElementById('quit-closed-desc');
const quitReloadBtn = document.getElementById('quit-reload-btn');
const gamepadDot = document.getElementById('gamepad-dot');
const gamepadName = document.getElementById('gamepad-name');
const gamepadBadge = document.getElementById('gamepad-badge');

const audioPlayer = new WebAudioPlayer();
const musicPlayer = new WebMusicPlayer();
const webStorage = new WebStorageBridge({
  onError: (msg) => showToast(msg, 3400),
});

function unlockAllAudio() {
  audioPlayer.unlock();
  musicPlayer.unlock();
}

function flushWebStorageAsync() {
  return webStorage.flushFromWasm({
    hasPending: has_pending_storage_ops,
    takeNextOp: take_next_storage_op,
    getBytes: get_storage_file_bytes,
    getModifiedSecs: get_storage_file_modified_secs,
  });
}

function flushWebStorage() {
  void flushWebStorageAsync();
}

// --- Parallel WASM Web Worker Pool (Off-Main-Thread Terrain Gen & Meshing) ---

const wasmWorkerPool = [];
let readyWasmWorkers = 0;

function initWasmWorkerPool() {
  if (typeof Worker === 'undefined') return;
  const hw = typeof navigator !== 'undefined' && navigator.hardwareConcurrency ? navigator.hardwareConcurrency : 4;
  const count = Math.max(2, Math.min(4, hw - 1));

  for (let i = 0; i < count; i++) {
    try {
      const worker = new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
      const slot = { worker, ready: false, inFlight: 0 };
      worker.onmessage = (e) => {
        const msg = e.data;
        if (!msg) return;
        if (msg.type === 'ready') {
          slot.ready = true;
          readyWasmWorkers++;
          if (readyWasmWorkers === 1) {
            set_wasm_workers_enabled(true);
            if (rendererSubtitle && usingWebGL) {
              rendererSubtitle.textContent = `WASM Web Edition • WebGL2 GPU • ${count} Web Workers • Web Audio`;
            }
          }
          return;
        }
        slot.inFlight = Math.max(0, slot.inFlight - 1);
        if (msg.type === 'gen_done' && msg.payload) {
          deliver_wasm_generated_chunk(new Uint8Array(msg.payload));
        } else if (msg.type === 'mesh_done' && msg.payload) {
          deliver_wasm_meshed_chunk(new Uint8Array(msg.payload));
        }
      };
      worker.onerror = (err) => {
        slot.inFlight = Math.max(0, slot.inFlight - 1);
        console.warn('RustCraft Web Worker error:', err);
      };
      wasmWorkerPool.push(slot);
    } catch (err) {
      console.warn('Web Workers unavailable, using budgeted main-thread fallback:', err);
      break;
    }
  }
}

function pickLeastBusyWorker() {
  let best = null;
  for (let i = 0; i < wasmWorkerPool.length; i++) {
    const s = wasmWorkerPool[i];
    if (!s.ready) continue;
    if (best === null || s.inFlight < best.inFlight) {
      best = s;
      if (s.inFlight === 0) break;
    }
  }
  return best;
}

function pumpWasmWorkerJobs() {
  if (readyWasmWorkers === 0) return;

  const genFlat = drain_pending_wasm_gen_jobs();
  for (let i = 0; i + 4 < genFlat.length; i += 5) {
    const target = pickLeastBusyWorker();
    if (!target) break;
    target.inFlight++;
    target.worker.postMessage({
      type: 'gen',
      dim: genFlat[i],
      cx: genFlat[i + 1],
      cz: genFlat[i + 2],
      seed: genFlat[i + 3] >>> 0,
      genType: genFlat[i + 4],
    });
  }

  for (let m = 0; m < 12; m++) {
    const meshJob = take_next_wasm_mesh_job();
    if (!meshJob) break;
    const target = pickLeastBusyWorker();
    if (!target) break;
    target.inFlight++;
    // Copy slice out of linear WASM heap into a standalone transferable ArrayBuffer
    const jobCopy = meshJob.slice().buffer;
    target.worker.postMessage({ type: 'mesh', job: jobCopy }, [jobCopy]);
  }
}

function parseBoolParam(params, key) {
  const raw = params.get(key);
  if (raw === null) return null;
  const val = raw.trim().toLowerCase();
  if (val === '1' || val === 'true' || val === 'yes') return true;
  if (val === '0' || val === 'false' || val === 'no') return false;
  return null;
}

function parseSeedParam(params) {
  const raw = params.get('seed');
  if (raw === null) return undefined;
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return undefined;
  const parsed = Number.parseInt(trimmed, 10);
  if (!Number.isSafeInteger(parsed) || parsed < 0 || parsed > 0xffffffff) return undefined;
  return parsed;
}

const urlParams = new URLSearchParams(window.location.search);
const isEmbedMode = document.body.classList.contains('embed-mode') || parseBoolParam(urlParams, 'embed') === true;
if (isEmbedMode) {
  document.body.classList.add('embed-mode');
}

const hideEmbedControls = parseBoolParam(urlParams, 'controls') === false;
if (hideEmbedControls && embedControls) {
  embedControls.classList.add('hidden');
}

const initialSeed = parseSeedParam(urlParams);
const initialMuted = parseBoolParam(urlParams, 'muted') === true;
const autoFullscreenParam = parseBoolParam(urlParams, 'autofullscreen');
const suppressFirstLaunchWarning = parseBoolParam(urlParams, 'nowarning') === true;

function loadWarningDismissed() {
  try {
    return localStorage.getItem(WEB_WARNING_DISMISSED_KEY) === 'true';
  } catch {
    return false;
  }
}

function saveWarningDismissed(dismissed) {
  try {
    localStorage.setItem(WEB_WARNING_DISMISSED_KEY, dismissed ? 'true' : 'false');
  } catch {
    // Ignore private browsing / cross-origin iframe storage restrictions
  }
}

let game = null;
let wasmMemory = null;
let canvasCtx = null;
let sharedImageData = null;
let usingWebGL = false;
let gameWidth = 960;
let gameHeight = 540;

let isPointerLocked = false;
let isGameCurrentlyPlaying = false;
let hasActiveGameSession = false;
let hasQuitGame = false;
let isQuitInProgress = false;
let isTextInputActive = false;
let isGamepadActive = false;
let expectedPointerRelease = false;
let lockGraceEvents = 0;
let lockAcquiredAt = 0;
let lastUnlockTime = 0;
let lastWasmClipboardText = null;
let lastTitle = '';
let toastTimeout = null;
let audioMuted = initialMuted;

let autoFullscreenEnabled =
  autoFullscreenParam !== null
    ? autoFullscreenParam
    : isEmbedMode
      ? false
      : loadAutoFullscreenPref();
if (autoFullscreenToggle) {
  autoFullscreenToggle.checked = autoFullscreenEnabled;
}

if (audioMuted) {
  audioPlayer.setMuted(true);
  musicPlayer.setMuted(true);
  if (muteBtn) {
    muteBtn.classList.add('muted');
    const label = muteBtn.querySelector('span');
    if (label) label.textContent = 'Dźwięk: WYŁ';
  }
}

function loadAutoFullscreenPref() {
  try {
    const val = localStorage.getItem(AUTO_FULLSCREEN_STORAGE_KEY);
    return val === null ? true : val === 'true';
  } catch {
    return true;
  }
}

function saveAutoFullscreenPref(enabled) {
  try {
    localStorage.setItem(AUTO_FULLSCREEN_STORAGE_KEY, enabled ? 'true' : 'false');
  } catch {
    // Ignore private-browsing storage restrictions
  }
}

function showToast(message, durationMs = 2600) {
  if (!toastBanner) return;
  toastBanner.textContent = message;
  toastBanner.classList.remove('hidden');
  if (toastTimeout) clearTimeout(toastTimeout);
  toastTimeout = setTimeout(() => {
    toastBanner.classList.add('hidden');
  }, durationMs);
}

// --- Cross-Browser Pointer Lock & Fullscreen Helpers (Chrome + Firefox) ---

function getPointerLockElement() {
  return document.pointerLockElement || document.mozPointerLockElement || document.webkitPointerLockElement || null;
}

function getFullscreenElement() {
  return document.fullscreenElement || document.webkitFullscreenElement || document.mozFullScreenElement || null;
}

function isFullscreen() {
  return Boolean(getFullscreenElement());
}

function isFullscreenSupported() {
  return Boolean(document.fullscreenEnabled || document.webkitFullscreenEnabled || document.mozFullScreenEnabled);
}

if (isEmbedMode && !isFullscreenSupported() && fullscreenBtn) {
  fullscreenBtn.style.display = 'none';
}

function focusGameCanvas() {
  try {
    window.focus();
    if (canvas && typeof canvas.focus === 'function') {
      canvas.focus({ preventScroll: true });
    }
  } catch {
    // Ignore cross-origin focus restrictions
  }
}

function requestPointerLockCompat(el) {
  const fn = el.requestPointerLock || el.mozRequestPointerLock || el.webkitRequestPointerLock;
  if (!fn) return false;

  try {
    // Chrome supports `unadjustedMovement` (raw mouse input); Firefox may throw or reject with NotSupportedError.
    const res = fn.call(el, { unadjustedMovement: true });
    if (res && typeof res.catch === 'function') {
      res.catch(() => {
        try {
          const fallback = fn.call(el);
          if (fallback && typeof fallback.catch === 'function') {
            fallback.catch(() => {});
          }
        } catch {
          // Ignore rejected user-gesture cooldown
        }
      });
    }
    return true;
  } catch {
    try {
      const fallback = fn.call(el);
      if (fallback && typeof fallback.catch === 'function') {
        fallback.catch(() => {});
      }
      return true;
    } catch {
      return false;
    }
  }
}

function exitPointerLockCompat() {
  const fn = document.exitPointerLock || document.mozExitPointerLock || document.webkitExitPointerLock;
  if (!fn) return;
  try {
    const res = fn.call(document);
    if (res && typeof res.catch === 'function') res.catch(() => {});
  } catch {
    // Ignore
  }
}

function requestFullscreenCompat(el) {
  const fn = el.requestFullscreen || el.webkitRequestFullscreen || el.mozRequestFullScreen;
  if (!fn) return false;
  try {
    const res = fn.call(el, { navigationUI: 'hide' });
    if (res && typeof res.catch === 'function') {
      res.catch(() => {
        try {
          const fallback = fn.call(el);
          if (fallback && typeof fallback.catch === 'function') fallback.catch(() => {});
        } catch {
          // Ignore
        }
      });
    }
    return true;
  } catch {
    try {
      const fallback = fn.call(el);
      if (fallback && typeof fallback.catch === 'function') fallback.catch(() => {});
      return true;
    } catch {
      return false;
    }
  }
}

function exitFullscreenCompat() {
  const fn = document.exitFullscreen || document.webkitExitFullscreen || document.mozCancelFullScreen;
  if (!fn) return;
  try {
    const res = fn.call(document);
    if (res && typeof res.catch === 'function') res.catch(() => {});
  } catch {
    // Ignore
  }
}

function syncKeyboardLock() {
  if (!navigator.keyboard || typeof navigator.keyboard.lock !== 'function') return;
  if (isFullscreen()) {
    const res = navigator.keyboard.lock(LOCK_KEYBOARD_KEYS);
    if (res && typeof res.catch === 'function') res.catch(() => {});
  } else if (typeof navigator.keyboard.unlock === 'function') {
    try {
      navigator.keyboard.unlock();
    } catch {
      // Ignore
    }
  }
}

function acquirePlayLock() {
  unlockAllAudio();
  if (autoFullscreenEnabled && isFullscreenSupported() && !isFullscreen()) {
    requestFullscreenCompat(canvasContainer);
  }
  if (!isPointerLocked && getPointerLockElement() !== canvas) {
    requestPointerLockCompat(canvas);
  }
}

function releasePlayLock() {
  expectedPointerRelease = true;
  if (isPointerLocked || getPointerLockElement() === canvas) {
    exitPointerLockCompat();
  }
}

function updateCanvasMousePos(evt) {
  if (!game) return;
  const rect = canvas.getBoundingClientRect();
  if (rect.width > 0 && rect.height > 0) {
    const x = ((evt.clientX - rect.left) * gameWidth) / rect.width;
    const y = ((evt.clientY - rect.top) * gameHeight) / rect.height;
    game.set_mouse_pos(x, y);
  }
}

function updatePointerLockPrompt() {
  if (!pointerlockPrompt) return;
  const shouldShow = isGameCurrentlyPlaying && !isPointerLocked && !isGamepadActive;
  if (shouldShow) {
    const msSinceUnlock = performance.now() - lastUnlockTime;
    if (pointerlockSubtext) {
      pointerlockSubtext.textContent =
        msSinceUnlock < 1300
          ? 'Odczekaj chwilę po Esc i kliknij, aby wrócić do gry'
          : autoFullscreenEnabled && isFullscreenSupported()
            ? 'Kliknij, aby wejść w pełny ekran i zablokować mysz'
            : 'Kliknij, aby zablokować mysz i obracać kamerą';
    }
    pointerlockPrompt.classList.remove('hidden');
  } else {
    pointerlockPrompt.classList.add('hidden');
  }
}

function updateFullscreenButtonUI() {
  if (!fullscreenBtn) return;
  const label = fullscreenBtn.querySelector('span');
  if (label) {
    label.textContent = isFullscreen() ? 'Wyjdź (F11)' : 'Pełny ekran';
  }
}

// --- Keyboard Listeners ---

const PREVENT_DEFAULT_CODES = new Set([
  'Space',
  'Tab',
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'F1',
  'F2',
  'F3',
  'F5',
  'F11',
  'Slash',
  'NumpadDivide',
]);

function isEmbedModalOpen() {
  return Boolean(embedModal && !embedModal.classList.contains('hidden'));
}

function isWarningModalOpen() {
  return Boolean(warningModal && !warningModal.classList.contains('hidden'));
}

function isQuitModalOpen() {
  return Boolean(quitModal && !quitModal.classList.contains('hidden'));
}

function isAnyModalOpen() {
  return isEmbedModalOpen() || isWarningModalOpen() || isQuitModalOpen();
}

window.addEventListener('keydown', (e) => {
  if (hasQuitGame) return;

  if (isAnyModalOpen()) {
    const modalCode = e.code || '';
    if (modalCode === 'Escape') {
      e.preventDefault();
      if (isQuitModalOpen()) closeQuitModal();
      if (isWarningModalOpen()) closeWarningModal(true);
      if (isEmbedModalOpen()) closeEmbedModal();
    } else if (modalCode === 'Enter' || modalCode === 'NumpadEnter') {
      if (isQuitModalOpen()) {
        e.preventDefault();
        void confirmQuitGame();
      } else if (isWarningModalOpen()) {
        e.preventDefault();
        closeWarningModal(true);
      }
    }
    return;
  }

  unlockAllAudio();
  if (!game) return;

  const code = e.code || '';

  // Web clipboard shortcuts when chat or text input is active
  if ((e.ctrlKey || e.metaKey) && !e.altKey && code === 'KeyC' && game.chat_is_open()) {
    e.preventDefault();
    const text = game.chat_copy_text();
    if (text && navigator.clipboard) {
      navigator.clipboard.writeText(text).catch(() => {});
    }
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && code === 'KeyV' && game.chat_is_open()) {
    e.preventDefault();
    if (navigator.clipboard) {
      navigator.clipboard
        .readText()
        .then((text) => {
          if (game) game.paste_chat_text(text);
        })
        .catch(() => {
          if (game) game.paste_chat_text(game.get_clipboard_text());
        });
    } else {
      game.paste_chat_text(game.get_clipboard_text());
    }
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && code === 'KeyV' && isTextInputActive) {
    // Let browser fire the native `paste` event for Multiplayer/CreateWorld text inputs
    return;
  }

  if (code === 'F11') {
    e.preventDefault();
    if (isFullscreen()) exitFullscreenCompat();
    else requestFullscreenCompat(canvasContainer);
    return;
  }

  if ((e.ctrlKey || e.metaKey) && !isTextInputActive && (isGameCurrentlyPlaying || isPointerLocked)) {
    e.preventDefault();
  }

  if (PREVENT_DEFAULT_CODES.has(code) && (isGameCurrentlyPlaying || isTextInputActive || isPointerLocked)) {
    e.preventDefault();
  }
  if (code === 'Backspace' && isTextInputActive) {
    e.preventDefault();
  }

  game.on_key_event(code, e.key || '', true, e.ctrlKey, e.altKey, e.metaKey);
});

window.addEventListener('keyup', (e) => {
  if (!game || isAnyModalOpen()) return;
  const code = e.code || '';
  game.on_key_event(code, e.key || '', false, e.ctrlKey, e.altKey, e.metaKey);
});

window.addEventListener('paste', (e) => {
  if (!game || !isTextInputActive || isAnyModalOpen()) return;
  const text = e.clipboardData ? e.clipboardData.getData('text') : '';
  if (text) {
    e.preventDefault();
    game.paste_text(text);
  }
});

// --- Mouse & Pointer Lock Listeners ---

window.addEventListener('mousemove', (e) => {
  if (!game || hasQuitGame) return;
  updateCanvasMousePos(e);

  if (isPointerLocked) {
    if (lockGraceEvents > 0) {
      lockGraceEvents--;
      return;
    }
    const dxRaw = e.movementX || 0;
    const dyRaw = e.movementY || 0;
    // Discard Chrome/Firefox center-warp jumps right after pointer lock acquisition
    if (performance.now() - lockAcquiredAt < 120 && (Math.abs(dxRaw) > 240 || Math.abs(dyRaw) > 240)) {
      return;
    }
    const dx = Math.max(-180, Math.min(180, dxRaw));
    const dy = Math.max(-180, Math.min(180, dyRaw));
    game.add_mouse_delta(dx, dy);
  }
});

function handlePlayOverlayOrCanvasClick(e) {
  if (hasQuitGame || isAnyModalOpen()) return;
  focusGameCanvas();
  unlockAllAudio();
  if (!game) return;
  updateCanvasMousePos(e);

  if (isGameCurrentlyPlaying && !isPointerLocked && !isGamepadActive) {
    // Consume the re-lock click so it does NOT swing/break blocks in-game!
    e.preventDefault();
    acquirePlayLock();
    return;
  }

  if (e.button === 1) {
    e.preventDefault(); // Prevent browser autoscroll wheel icon on middle-click
  }
  game.set_mouse_button(e.button, true);
}

canvas.addEventListener('mousedown', handlePlayOverlayOrCanvasClick);

if (pointerlockPrompt) {
  pointerlockPrompt.addEventListener('mousedown', (e) => {
    e.preventDefault();
    e.stopPropagation();
    focusGameCanvas();
    unlockAllAudio();
    if (isGameCurrentlyPlaying && !isPointerLocked) {
      acquirePlayLock();
    }
  });
}

window.addEventListener('mouseup', (e) => {
  if (!game || hasQuitGame) return;
  game.set_mouse_button(e.button, false);
});

canvas.addEventListener('mouseleave', () => {
  if (game && !hasQuitGame && !isPointerLocked) {
    game.set_mouse_valid(false);
  }
});

canvas.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  if (!game || hasQuitGame || !game.chat_is_open() || !navigator.clipboard) return;
  lastWasmClipboardText = null;
  navigator.clipboard
    .readText()
    .then((text) => {
      if (game) game.set_clipboard_text(text);
    })
    .catch(() => {});
});

canvas.addEventListener(
  'wheel',
  (e) => {
    if (!game || hasQuitGame) return;
    if (Math.abs(e.deltaY) > 0) {
      game.add_scroll_delta(e.deltaY < 0 ? 1 : -1);
    }
    e.preventDefault();
  },
  { passive: false }
);

function handlePointerLockChange() {
  const lockedNow = getPointerLockElement() === canvas;
  const wasLocked = isPointerLocked;
  isPointerLocked = lockedNow;
  document.body.classList.toggle('pointer-locked', lockedNow);

  if (game) {
    game.set_pointer_locked(lockedNow);
  }

  if (lockedNow && !wasLocked) {
    lockGraceEvents = 2;
    lockAcquiredAt = performance.now();
    expectedPointerRelease = false;
  } else if (!lockedNow && wasLocked) {
    lastUnlockTime = performance.now();
    if (game) {
      game.clear_inputs();
    }
    if (expectedPointerRelease) {
      expectedPointerRelease = false;
    } else if (isGameCurrentlyPlaying && !isGamepadActive && game) {
      // Pressing Esc in Chrome or Firefox unlocks pointer: immediately enter Pause Menu.
      game.request_pause();
    }
  }
  updatePointerLockPrompt();
}

function handlePointerLockError() {
  isPointerLocked = false;
  if (game) {
    game.set_pointer_locked(false);
  }
  updatePointerLockPrompt();
  if (isGameCurrentlyPlaying && !isGamepadActive) {
    showToast('Kliknij ponownie w okno gry, aby zablokować mysz (limit przeglądarki po Esc).', 2400);
  }
}

document.addEventListener('pointerlockchange', handlePointerLockChange);
document.addEventListener('mozpointerlockchange', handlePointerLockChange);
document.addEventListener('webkitpointerlockchange', handlePointerLockChange);
document.addEventListener('pointerlockerror', handlePointerLockError);
document.addEventListener('mozpointerlockerror', handlePointerLockError);
document.addEventListener('webkitpointerlockerror', handlePointerLockError);

function handleFullscreenChange() {
  updateFullscreenButtonUI();
  syncKeyboardLock();
  // Firefox often completes fullscreen asynchronously after click; retry pointer lock now.
  if (isFullscreen() && isGameCurrentlyPlaying && !isPointerLocked && !isGamepadActive) {
    requestPointerLockCompat(canvas);
  }
}

document.addEventListener('fullscreenchange', handleFullscreenChange);
document.addEventListener('webkitfullscreenchange', handleFullscreenChange);
document.addEventListener('mozfullscreenchange', handleFullscreenChange);

window.addEventListener('beforeunload', (e) => {
  if (hasActiveGameSession) {
    e.preventDefault();
    e.returnValue = '';
  }
});

window.addEventListener('blur', () => {
  if (game) {
    game.clear_inputs();
    if (isGameCurrentlyPlaying) {
      game.request_pause();
    }
  }
  if (isPointerLocked) {
    expectedPointerRelease = true;
    exitPointerLockCompat();
  }
});

document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    flushWebStorage();
    audioPlayer.suspend();
    musicPlayer.suspend();
    if (game) {
      game.clear_inputs();
      if (isGameCurrentlyPlaying) {
        game.request_pause();
      }
    }
  } else if (!hasQuitGame) {
    audioPlayer.resume();
    musicPlayer.resume();
  }
});

window.addEventListener('pagehide', () => {
  flushWebStorage();
});

// --- Header Controls ---

if (fullscreenBtn) {
  fullscreenBtn.addEventListener('click', () => {
    unlockAllAudio();
    if (!isFullscreen()) {
      requestFullscreenCompat(canvasContainer);
      if (isGameCurrentlyPlaying && !isPointerLocked && !isGamepadActive) {
        requestPointerLockCompat(canvas);
      }
    } else {
      exitFullscreenCompat();
    }
  });
}

if (autoFullscreenToggle) {
  autoFullscreenToggle.addEventListener('change', (e) => {
    autoFullscreenEnabled = Boolean(e.target.checked);
    saveAutoFullscreenPref(autoFullscreenEnabled);
    showToast(
      autoFullscreenEnabled
        ? 'Auto pełny ekran włączony (zalecane)'
        : 'Auto pełny ekran wyłączony',
      1800
    );
  });
}

if (muteBtn) {
  muteBtn.addEventListener('click', () => {
    unlockAllAudio();
    audioMuted = !audioMuted;
    audioPlayer.setMuted(audioMuted);
    musicPlayer.setMuted(audioMuted);
    muteBtn.classList.toggle('muted', audioMuted);
    const label = muteBtn.querySelector('span');
    if (label) {
      label.textContent = audioMuted ? 'Dźwięk: WYŁ' : 'Dźwięk: WŁ';
    }
  });
}

// --- Embed / Iframe Modal ---

function updateEmbedSnippet() {
  if (!embedCodeTextarea) return;
  const targetUrl = new URL('embed.html', window.location.href);
  targetUrl.search = '';
  if (embedOptAutofullscreen && embedOptAutofullscreen.checked) {
    targetUrl.searchParams.set('autofullscreen', '1');
  }
  if (embedOptControls && !embedOptControls.checked) {
    targetUrl.searchParams.set('controls', '0');
  }
  if (embedOptMuted && embedOptMuted.checked) {
    targetUrl.searchParams.set('muted', '1');
  }

  const finalSrc = targetUrl.toString();
  if (embedPreviewLink) {
    embedPreviewLink.href = finalSrc;
  }

  embedCodeTextarea.value = [
    '<iframe',
    `  src="${finalSrc}"`,
    '  width="960"',
    '  height="540"',
    '  style="border:0;border-radius:12px;background:#000;max-width:100%;"',
    '  allow="fullscreen; pointer-lock; gamepad; autoplay; clipboard-read; clipboard-write"',
    '  allowfullscreen',
    '  loading="lazy"',
    '  title="RustCraft"',
    '></iframe>',
  ].join('\n');
}

function openEmbedModal() {
  if (!embedModal) return;
  if (isPointerLocked) {
    releasePlayLock();
  }
  if (game) {
    game.clear_inputs();
    if (isGameCurrentlyPlaying) {
      game.request_pause();
    }
  }
  updateEmbedSnippet();
  embedModal.classList.remove('hidden');
}

function closeEmbedModal() {
  if (!embedModal) return;
  embedModal.classList.add('hidden');
}

if (embedBtn && embedModal) {
  embedBtn.addEventListener('click', openEmbedModal);
}

if (embedCloseBtn) {
  embedCloseBtn.addEventListener('click', closeEmbedModal);
}

if (embedModal) {
  embedModal.addEventListener('click', (e) => {
    if (e.target === embedModal) {
      closeEmbedModal();
    }
  });
}

// --- First-Launch Browser Limitations Warning Modal ---

function openWarningModal() {
  if (!warningModal) return;
  if (isPointerLocked) {
    releasePlayLock();
  }
  if (game) {
    game.clear_inputs();
    if (isGameCurrentlyPlaying) {
      game.request_pause();
    }
  }
  if (warningDontShow) {
    warningDontShow.checked = true;
  }
  warningModal.classList.remove('hidden');
}

function closeWarningModal(persistCheckbox = true) {
  if (!warningModal) return;
  warningModal.classList.add('hidden');
  if (persistCheckbox && warningDontShow && warningDontShow.checked) {
    saveWarningDismissed(true);
  }
}

if (warningBtn && warningModal) {
  warningBtn.addEventListener('click', openWarningModal);
}

if (warningAcceptBtn) {
  warningAcceptBtn.addEventListener('click', () => {
    unlockAllAudio();
    closeWarningModal(true);
  });
}

if (warningCloseBtn) {
  warningCloseBtn.addEventListener('click', () => closeWarningModal(true));
}

if (warningModal) {
  warningModal.addEventListener('click', (e) => {
    if (e.target === warningModal) {
      closeWarningModal(true);
    }
  });
}

// --- Quit Game Confirmation & Tab-Close Flow ---

function getQuitCopy(lang, hasWorld) {
  if (lang === 'pl') {
    return {
      title: 'Wyjść z gry?',
      desc: hasWorld
        ? 'Świat i ustawienia zostaną zapisane w przeglądarce, a następnie karta zostanie zamknięta.'
        : 'Ustawienia zostaną zapisane w przeglądarce, a następnie karta zostanie zamknięta.',
      cancel: 'Anuluj',
      confirm: hasWorld ? 'Zapisz i wyjdź' : 'Wyjdź z gry',
      saving: 'Zapisywanie...',
      closedTitle: hasWorld ? 'Gra została zapisana' : 'Zakończono grę',
      closedDesc: 'Możesz teraz bezpiecznie zamknąć tę kartę przeglądarki.',
      reload: 'Uruchom ponownie',
    };
  }
  return {
    title: 'Quit Game?',
    desc: hasWorld
      ? 'Your world and settings will be saved in browser storage, then this tab will close.'
      : 'Your settings will be saved in browser storage, then this tab will close.',
    cancel: 'Cancel',
    confirm: hasWorld ? 'Save & Quit' : 'Quit Game',
    saving: 'Saving...',
    closedTitle: hasWorld ? 'Game Saved' : 'Session Closed',
    closedDesc: 'You can close this tab now.',
    reload: 'Reload Game',
  };
}

function currentQuitLanguage() {
  if (game && typeof game.language_code === 'function') {
    try {
      return game.language_code();
    } catch {
      // Fall through to browser language
    }
  }
  const navLang = (navigator.language || '').toLowerCase();
  return navLang.startsWith('pl') ? 'pl' : 'en';
}

function openQuitModal() {
  if (hasQuitGame || isQuitInProgress) return;
  if (isPointerLocked) {
    releasePlayLock();
  }
  if (game) {
    game.clear_inputs();
  }
  if (!quitModal) {
    void confirmQuitGame();
    return;
  }
  if (isQuitModalOpen()) return;

  const hasWorld = Boolean(
    game && typeof game.has_active_world_session === 'function' && game.has_active_world_session()
  );
  const copy = getQuitCopy(currentQuitLanguage(), hasWorld);
  if (quitModalTitle) quitModalTitle.textContent = copy.title;
  if (quitModalDesc) quitModalDesc.textContent = copy.desc;
  if (quitCancelBtn) {
    quitCancelBtn.textContent = copy.cancel;
    quitCancelBtn.disabled = false;
  }
  if (quitConfirmBtn) {
    quitConfirmBtn.textContent = copy.confirm;
    quitConfirmBtn.disabled = false;
  }
  quitModal.classList.remove('hidden');
  if (quitConfirmBtn) {
    quitConfirmBtn.focus();
  }
}

function closeQuitModal() {
  if (isQuitInProgress || !quitModal) return;
  quitModal.classList.add('hidden');
  focusGameCanvas();
}

async function confirmQuitGame() {
  if (isQuitInProgress || hasQuitGame) return;
  isQuitInProgress = true;

  const hasWorld = Boolean(
    game && typeof game.has_active_world_session === 'function' && game.has_active_world_session()
  );
  const copy = getQuitCopy(currentQuitLanguage(), hasWorld);

  if (quitConfirmBtn) {
    quitConfirmBtn.disabled = true;
    quitConfirmBtn.textContent = copy.saving;
  }
  if (quitCancelBtn) {
    quitCancelBtn.disabled = true;
  }

  try {
    if (game && typeof game.save_and_prepare_quit === 'function') {
      game.save_and_prepare_quit();
    }
    await flushWebStorageAsync();
  } catch (err) {
    console.warn('Error while saving world before closing tab:', err);
  }

  hasActiveGameSession = false;
  isGameCurrentlyPlaying = false;
  hasQuitGame = true;
  isQuitInProgress = false;

  audioPlayer.suspend();
  musicPlayer.suspend();
  if (isPointerLocked) {
    releasePlayLock();
  }
  if (isFullscreen()) {
    exitFullscreenCompat();
  }
  if (quitModal) {
    quitModal.classList.add('hidden');
  }
  if (pointerlockPrompt) {
    pointerlockPrompt.classList.add('hidden');
  }
  if (quitClosedTitle) quitClosedTitle.textContent = copy.closedTitle;
  if (quitClosedDesc) quitClosedDesc.textContent = copy.closedDesc;
  if (quitReloadBtn) quitReloadBtn.textContent = copy.reload;
  if (quitClosedOverlay) {
    quitClosedOverlay.classList.add('active');
  }

  if (window.self !== window.top) {
    try {
      window.parent.postMessage({ type: 'rustcraft:quit' }, '*');
    } catch {
      // Ignore restricted parent origin messaging
    }
  }

  // Attempt to close the browser tab; browsers block window.close() for tabs not opened by script,
  // in which case the clean "You can close this tab now" overlay remains visible with all data saved.
  try {
    window.close();
  } catch {
    // Fallback overlay is already active
  }
}

if (quitCloseBtn) {
  quitCloseBtn.addEventListener('click', closeQuitModal);
}

if (quitCancelBtn) {
  quitCancelBtn.addEventListener('click', closeQuitModal);
}

if (quitConfirmBtn) {
  quitConfirmBtn.addEventListener('click', () => {
    void confirmQuitGame();
  });
}

if (quitModal) {
  quitModal.addEventListener('click', (e) => {
    if (e.target === quitModal) {
      closeQuitModal();
    }
  });
}

if (quitReloadBtn) {
  quitReloadBtn.addEventListener('click', () => {
    window.location.reload();
  });
}

[embedOptAutofullscreen, embedOptControls, embedOptMuted].forEach((checkbox) => {
  if (checkbox) {
    checkbox.addEventListener('change', updateEmbedSnippet);
  }
});

if (embedCopyBtn && embedCodeTextarea) {
  embedCopyBtn.addEventListener('click', async () => {
    const code = embedCodeTextarea.value;
    let copied = false;
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      try {
        await navigator.clipboard.writeText(code);
        copied = true;
      } catch {
        copied = false;
      }
    }
    if (!copied) {
      embedCodeTextarea.select();
      embedCodeTextarea.setSelectionRange(0, code.length);
      try {
        copied = document.execCommand('copy');
      } catch {
        copied = false;
      }
    }
    showToast(
      copied ? 'Skopiowano kod iframe do schowka!' : 'Zaznaczono kod — naciśnij Ctrl+C',
      2200
    );
  });
}

// --- Gamepad Status UI ---

initGamepadListeners((connected, gp) => {
  if (connected) {
    showToast(`Podłączono pad: ${(gp.id || 'Gamepad').slice(0, 36)}`, 2400);
  } else {
    showToast('Odłączono kontroler', 1800);
  }
});

function updateGamepadUI(gp) {
  if (!gamepadDot || !gamepadName) return;
  if (gp.connected) {
    gamepadDot.classList.add('connected');
    const shortName = gp.primaryName.length > 34 ? `${gp.primaryName.slice(0, 31)}...` : gp.primaryName;
    gamepadName.textContent = gp.count > 1 ? `${shortName} (+${gp.count - 1})` : shortName;
    if (gamepadBadge) {
      gamepadBadge.textContent = gp.hasRumble ? `${gp.mappingLabel} • Wibracje` : gp.mappingLabel;
      gamepadBadge.classList.add('active');
    }
  } else {
    gamepadDot.classList.remove('connected');
    gamepadName.textContent = 'Brak podłączonego kontrolera';
    if (gamepadBadge) {
      gamepadBadge.textContent = 'Gotowy';
      gamepadBadge.classList.remove('active');
    }
  }
}

// --- Main Loop ---

let lastTime = performance.now();
let fpsFrames = 0;
let fpsTimer = performance.now();

function frameLoop(now) {
  if (hasQuitGame) return;

  const dt = Math.min(Math.max((now - lastTime) / 1000.0, 0.0001), 0.1);
  lastTime = now;

  const gp = pollGamepads();
  updateGamepadUI(gp);

  if (game) {
    try {
      game.set_gamepad(gp.connected, gp.lx, gp.ly, gp.rx, gp.ry, gp.lt, gp.rt, gp.mask);

      const wasPlaying = isGameCurrentlyPlaying;
      const flags = game.step(dt);

      const playingNow = (flags & FLAG_PLAYING) !== 0;
      const captureRequested = (flags & FLAG_CAPTURE_MOUSE) !== 0;
      const releaseRequested = (flags & FLAG_RELEASE_MOUSE) !== 0;
      const toggleFsRequested = (flags & FLAG_TOGGLE_FULLSCREEN) !== 0;
      const quitRequested = (flags & FLAG_QUIT_REQUESTED) !== 0;
      const chatOpen = (flags & FLAG_CHAT_OPEN) !== 0;
      isTextInputActive = (flags & FLAG_TEXT_INPUT_ACTIVE) !== 0;
      isGamepadActive = (flags & FLAG_GAMEPAD_ACTIVE) !== 0;
      const cursorHidden = (flags & FLAG_CURSOR_HIDDEN) !== 0;
      const hasRumble = (flags & FLAG_HAS_RUMBLE) !== 0;

      isGameCurrentlyPlaying = playingNow;
      if (playingNow) {
        hasActiveGameSession = true;
      }

      // Zero-copy blit for CPU Software fallback (WebGL2 presents directly to <canvas>)
      if (!usingWebGL && wasmMemory && sharedImageData && canvasCtx) {
        const ptr = game.get_rgba_ptr();
        const len = game.get_rgba_len();
        const wasmView = new Uint8Array(wasmMemory.buffer, ptr, len);
        sharedImageData.data.set(wasmView);
        canvasCtx.putImageData(sharedImageData, 0, 0);
      }

      audioPlayer.pump(game, wasmMemory);
      musicPlayer.update(dt, game.music_context_code(), game.music_effective_volume(), game);

      if (hasRumble) {
        triggerRumble(game.rumble_strong(), game.rumble_weak(), game.rumble_duration_ms());
      }

      if (chatOpen) {
        const clipboardText = game.get_clipboard_text();
        if (clipboardText && clipboardText !== lastWasmClipboardText) {
          lastWasmClipboardText = clipboardText;
          if (navigator.clipboard) {
            navigator.clipboard.writeText(clipboardText).catch(() => {});
          }
        }
      }

      if (toggleFsRequested) {
        if (isFullscreen()) exitFullscreenCompat();
        else requestFullscreenCompat(canvasContainer);
      }

      if (releaseRequested && isPointerLocked) {
        releasePlayLock();
      } else if (
        (captureRequested || (!wasPlaying && playingNow)) &&
        !isPointerLocked &&
        !isGamepadActive
      ) {
        acquirePlayLock();
      }

      if (quitRequested) {
        if (isFullscreen()) {
          exitFullscreenCompat();
        }
        openQuitModal();
      }

      canvas.style.cursor = cursorHidden && !isPointerLocked ? 'none' : playingNow ? 'crosshair' : 'default';

      const title = game.frame_title();
      if (title && title !== lastTitle) {
        lastTitle = title;
        document.title = title;
      }

      updatePointerLockPrompt();
      pumpWasmWorkerJobs();
      flushWebStorage();
    } catch (err) {
      console.error('Error in RustCraft WASM game loop:', err);
    }
  }

  fpsFrames++;
  if (now - fpsTimer >= 500) {
    const currentFps = Math.round((fpsFrames * 1000) / (now - fpsTimer));
    if (fpsText) fpsText.textContent = `${currentFps} FPS`;
    fpsFrames = 0;
    fpsTimer = now;
  }

  if (!hasQuitGame) {
    requestAnimationFrame(frameLoop);
  }
}

canvas.addEventListener('webglcontextlost', (e) => {
  e.preventDefault();
  if (game && isGameCurrentlyPlaying) {
    game.request_pause();
  }
  showToast('Utracono kontekst GPU WebGL2 — czekam na przywrócenie...', 3200);
});

canvas.addEventListener('webglcontextrestored', () => {
  showToast('Kontekst WebGL2 przywrócony — odśwież stronę jeśli tekstury zniknęły.', 3200);
});

async function start() {
  try {
    const musicInitPromise = musicPlayer.init();
    const wasmExports = await init();
    wasmMemory = wasmExports.memory;
    initWasmWorkerPool();

    const savedFiles = await webStorage.init();
    await musicInitPromise;
    for (const file of savedFiles) {
      preload_storage_file(file.path, file.data, file.modifiedSecs);
    }

    // DLACZEGO: WebGame::new tworzy WebGL2 na <canvas>; getContext('2d') wolno wywołać tylko jako fallback CPU.
    game = new WebGame('game-canvas', initialSeed);
    usingWebGL = game.is_webgl_active();
    gameWidth = game.get_width();
    gameHeight = game.get_height();
    canvas.width = gameWidth;
    canvas.height = gameHeight;

    if (!usingWebGL) {
      canvasCtx = canvas.getContext('2d', { alpha: false, desynchronized: true });
      sharedImageData = canvasCtx.createImageData(gameWidth, gameHeight);
    }

    if (rendererSubtitle) {
      const modeText = usingWebGL ? 'WebGL2 GPU (OpenGL ES 3.0)' : 'CPU Software Fallback';
      rendererSubtitle.textContent = `WASM Web Edition • ${modeText} • Web Audio + Gamepad`;
    }

    updateFullscreenButtonUI();
    loadingOverlay.classList.remove('active');

    if (!suppressFirstLaunchWarning && !loadWarningDismissed()) {
      openWarningModal();
    }

    if (window.self !== window.top) {
      try {
        window.parent.postMessage(
          {
            type: 'rustcraft:ready',
            renderer: usingWebGL ? 'webgl2' : 'software',
            width: gameWidth,
            height: gameHeight,
          },
          '*'
        );
      } catch {
        // Ignore restricted parent origin messaging
      }
    }

    requestAnimationFrame(frameLoop);
  } catch (err) {
    const heading = document.createElement('h2');
    heading.style.color = '#ef4444';
    heading.textContent = 'Błąd inicjalizacji WebAssembly';
    const message = document.createElement('p');
    message.style.color = '#fca5a5';
    message.style.maxWidth = '520px';
    message.style.textAlign = 'center';
    message.textContent = String(err);
    loadingOverlay.replaceChildren(heading, message);
    console.error('WASM initialization failed:', err);
  }
}

start();
