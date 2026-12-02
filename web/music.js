// Streaming browser soundtrack player (Ogg Opus / Ogg Vorbis / WAV via HTMLAudioElement).
// Fetches `./soundtracks/web_index.json`, shuffles category/uncategorized playlists without repeats,
// respects autoplay & mute policies, and syncs track progress back into Rust's `MusicToast`.

const CATEGORY_NAMES = ['menu', 'survival', 'creative', 'uncategorized'];
const FADE_OUT_DURATION = 1.5;
const SYNC_INTERVAL_SECONDS = 0.25;

function clamp01(val) {
  if (typeof val !== 'number' || Number.isNaN(val)) return 0;
  return Math.max(0, Math.min(1, val));
}

function encodeRelativePath(relPath) {
  return String(relPath || '')
    .split('/')
    .filter((seg) => seg.length > 0)
    .map((seg) => encodeURIComponent(seg))
    .join('/');
}

function shuffleInPlace(arr) {
  for (let i = arr.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    const tmp = arr[i];
    arr[i] = arr[j];
    arr[j] = tmp;
  }
}

export class WebMusicPlayer {
  constructor() {
    this.tracks = [];
    this.initialized = false;
    this.unlocked = false;
    this.muted = false;
    this.tabSuspended = false;
    this.pausedByMute = false;

    this.minDelaySeconds = 12.0;
    this.maxDelaySeconds = 35.0;
    this.delayTimer = 1.5;

    this.currentTrackIdx = -1;
    this.lastPlayedIdx = -1;
    this.uncategorizedQueue = [];

    this.fadeOutTimer = 0.0;
    this.lastTargetVolume = 0.5;
    this.syncTimer = 0.0;
    this.needsSync = false;

    this.audio = new Audio();
    this.audio.preload = 'auto';
    this.audio.loop = false;

    this.audio.addEventListener('ended', () => {
      this.currentTrackIdx = -1;
      this.fadeOutTimer = 0.0;
      this.pausedByMute = false;
      this.delayTimer = this._randomDelay();
      this.needsSync = true;
    });

    this.audio.addEventListener('loadedmetadata', () => {
      this.needsSync = true;
    });

    this.audio.addEventListener('error', () => {
      if (this.currentTrackIdx >= 0) {
        const failed = this.tracks[this.currentTrackIdx];
        console.warn('Soundtrack playback error for', failed ? failed.file : 'unknown track');
      }
      this.currentTrackIdx = -1;
      this.fadeOutTimer = 0.0;
      this.pausedByMute = false;
      this.delayTimer = 2.0;
      this.needsSync = true;
    });
  }

  async init() {
    try {
      const resp = await fetch('./soundtracks/web_index.json', { cache: 'no-cache' });
      if (!resp.ok) {
        this.initialized = true;
        return;
      }
      const manifest = await resp.json();
      if (typeof manifest.min_delay_seconds === 'number' && manifest.min_delay_seconds >= 1) {
        this.minDelaySeconds = manifest.min_delay_seconds;
      }
      if (typeof manifest.max_delay_seconds === 'number') {
        this.maxDelaySeconds = Math.max(this.minDelaySeconds, manifest.max_delay_seconds);
      }
      if (Array.isArray(manifest.tracks)) {
        this.tracks = manifest.tracks
          .filter((t) => t && typeof t.file === 'string' && t.file.length > 0)
          .map((t) => {
            const cats = Array.isArray(t.categories) && t.categories.length > 0
              ? t.categories.map((c) => String(c).toLowerCase())
              : [String(t.category || 'uncategorized').toLowerCase()];
            const primaryCat = cats[0] || 'uncategorized';
            const catIdx = CATEGORY_NAMES.indexOf(primaryCat);
            return {
              id: String(t.id || t.file),
              title: String(t.title || t.name || t.id || 'Track'),
              artist: String(t.artist || 'RustCraft'),
              file: t.file,
              categories: cats,
              primaryCategoryCode: catIdx >= 0 ? catIdx : 3,
            };
          });
      }
    } catch (err) {
      console.warn('Could not load soundtrack index:', err);
    } finally {
      this.initialized = true;
    }
  }

  unlock() {
    this.unlocked = true;
    if (this.currentTrackIdx >= 0 && this.audio.paused && !this.tabSuspended && !this.muted && this.lastTargetVolume > 0.001) {
      this._playAudioElement();
    }
  }

  setMuted(muted) {
    this.muted = Boolean(muted);
    this.needsSync = true;
    if (this.muted && !this.audio.paused) {
      this.audio.pause();
      this.pausedByMute = true;
    }
  }

  suspend() {
    this.tabSuspended = true;
    if (!this.audio.paused) {
      this.audio.pause();
    }
  }

  resume() {
    this.tabSuspended = false;
    if (this.currentTrackIdx >= 0 && this.unlocked && !this.muted && !this.pausedByMute && this.lastTargetVolume > 0.001) {
      this._playAudioElement();
    }
  }

  _randomDelay() {
    if (this.maxDelaySeconds <= this.minDelaySeconds) {
      return this.minDelaySeconds;
    }
    return this.minDelaySeconds + Math.random() * (this.maxDelaySeconds - this.minDelaySeconds);
  }

  _matchesContext(track, contextCode) {
    const ctxName = CATEGORY_NAMES[contextCode] || 'menu';
    return track.categories.includes(ctxName) || track.categories.includes('uncategorized');
  }

  _chooseNextTrackIdx(contextCode) {
    const eligible = [];
    for (let i = 0; i < this.tracks.length; i++) {
      if (this._matchesContext(this.tracks[i], contextCode)) {
        eligible.push(i);
      }
    }
    if (eligible.length === 0) return -1;

    const uncategorized = eligible.filter((idx) => this.tracks[idx].categories.includes('uncategorized'));
    if (uncategorized.length > 0) {
      this.uncategorizedQueue = this.uncategorizedQueue.filter((idx) => uncategorized.includes(idx));
      if (this.uncategorizedQueue.length === 0) {
        this.uncategorizedQueue = uncategorized.slice();
        shuffleInPlace(this.uncategorizedQueue);
        if (this.uncategorizedQueue.length > 1 && this.uncategorizedQueue[0] === this.lastPlayedIdx) {
          const last = this.uncategorizedQueue.length - 1;
          const tmp = this.uncategorizedQueue[0];
          this.uncategorizedQueue[0] = this.uncategorizedQueue[last];
          this.uncategorizedQueue[last] = tmp;
        }
      }
      if (this.uncategorizedQueue.length > 0) {
        return this.uncategorizedQueue.shift();
      }
    }

    const pool = eligible.length > 1
      ? eligible.filter((idx) => idx !== this.lastPlayedIdx)
      : eligible;
    return pool[Math.floor(Math.random() * pool.length)];
  }

  _playAudioElement() {
    const playPromise = this.audio.play();
    if (playPromise && typeof playPromise.catch === 'function') {
      playPromise.catch((err) => {
        if (err && err.name === 'NotAllowedError') {
          this.unlocked = false;
        } else if (err && err.name !== 'AbortError') {
          console.warn('Soundtrack play failed:', err);
        }
      });
    }
  }

  _startNextTrack(contextCode, targetVolume) {
    const idx = this._chooseNextTrackIdx(contextCode);
    if (idx < 0) return;

    const track = this.tracks[idx];
    this.currentTrackIdx = idx;
    this.lastPlayedIdx = idx;
    this.fadeOutTimer = 0.0;
    this.pausedByMute = false;

    this.audio.src = `./soundtracks/${encodeRelativePath(track.file)}`;
    this.audio.currentTime = 0;
    this.audio.volume = clamp01(targetVolume);
    this._playAudioElement();
    this.needsSync = true;
  }

  update(dt, contextCode, effectiveVolume, game) {
    if (!this.initialized || this.tracks.length === 0) {
      return;
    }

    const targetVolume = this.muted ? 0.0 : clamp01(effectiveVolume);
    this.lastTargetVolume = targetVolume;

    if (this.currentTrackIdx >= 0) {
      const current = this.tracks[this.currentTrackIdx];
      if (current && !this._matchesContext(current, contextCode) && this.fadeOutTimer <= 0.0) {
        this.fadeOutTimer = FADE_OUT_DURATION;
      }

      if (this.fadeOutTimer > 0.0) {
        this.fadeOutTimer -= dt;
        if (this.fadeOutTimer <= 0.0) {
          this.audio.pause();
          this.currentTrackIdx = -1;
          this.fadeOutTimer = 0.0;
          this.delayTimer = 2.0;
          this.needsSync = true;
        } else {
          this.audio.volume = clamp01(targetVolume * (this.fadeOutTimer / FADE_OUT_DURATION));
        }
      } else if (targetVolume <= 0.001) {
        this.audio.volume = 0.0;
        if (!this.audio.paused) {
          this.audio.pause();
          this.pausedByMute = true;
          this.needsSync = true;
        }
      } else {
        this.audio.volume = targetVolume;
        if (this.pausedByMute && this.unlocked && !this.tabSuspended) {
          this.pausedByMute = false;
          this._playAudioElement();
          this.needsSync = true;
        }
      }
    } else if (this.unlocked && !this.tabSuspended && targetVolume > 0.001) {
      this.delayTimer -= dt;
      if (this.delayTimer <= 0.0) {
        this._startNextTrack(contextCode, targetVolume);
        this.delayTimer = this._randomDelay();
      }
    }

    this.syncTimer += dt;
    if (game && (this.needsSync || (this.currentTrackIdx >= 0 && this.syncTimer >= SYNC_INTERVAL_SECONDS))) {
      this.needsSync = false;
      this.syncTimer = 0.0;

      const track = this.currentTrackIdx >= 0 ? this.tracks[this.currentTrackIdx] : null;
      const isPlaying = Boolean(track && !this.audio.paused && !this.audio.ended && targetVolume > 0.001);
      const duration = track && Number.isFinite(this.audio.duration) && this.audio.duration > 0
        ? this.audio.duration
        : 0.0;
      const progress = duration > 0 ? clamp01(this.audio.currentTime / duration) : 0.0;

      game.sync_external_music(
        isPlaying,
        track ? track.title : '',
        track ? track.artist : '',
        track ? track.primaryCategoryCode : 3,
        progress,
        duration
      );
    }
  }
}
