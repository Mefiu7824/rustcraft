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
    this.playlist = null;
    this.currentBiome = '';
    this.nextGapOverride = null;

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
      await this._loadPlaylist();
    } catch (err) {
      console.warn('Could not load soundtrack index:', err);
    } finally {
      this.initialized = true;
    }
  }

  async _loadPlaylist() {
    try {
      const resp = await fetch('./soundtracks/playlist.json', { cache: 'no-cache' });
      if (!resp.ok) return;
      const cfg = await resp.json();
      if (!cfg || cfg.version !== 1 || !Array.isArray(cfg.rules)) {
        console.warn('Ignoring invalid soundtracks/playlist.json');
        return;
      }
      const normName = (s) => String(s || '').replace(/[\s_-]+/g, '').toLowerCase();
      const parseGap = (g) => {
        if (!Array.isArray(g) || g.length < 2) return null;
        const a = Number(g[0]);
        const b = Number(g[1]);
        if (!Number.isFinite(a) || !Number.isFinite(b) || a < 0 || b < a) return null;
        return [Math.max(0.5, a), Math.max(Math.max(0.5, a), b)];
      };
      const defaultGap = parseGap(cfg.default_gap_seconds);
      const parsedRules = cfg.rules
        .map((rule, idx) => {
          if (!rule || typeof rule !== 'object' || !rule.trigger || !Array.isArray(rule.tracks)) {
            return null;
          }
          const tType = String(rule.trigger.type || '').trim().toLowerCase();
          if (tType !== 'any' && tType !== 'biome') return null;
          const biomes = tType === 'biome' && Array.isArray(rule.trigger.biomes)
            ? rule.trigger.biomes.map(normName).filter(Boolean)
            : [];
          if (tType === 'biome' && biomes.length === 0) return null;
          const entries = [];
          for (const item of rule.tracks) {
            if (typeof item === 'string' && item.trim()) {
              entries.push({ file: item.trim(), weight: 1.0 });
            } else if (item && typeof item === 'object' && typeof item.file === 'string' && item.file.trim()) {
              const w = item.weight === undefined ? 1.0 : Number(item.weight);
              if (Number.isFinite(w) && w > 0) {
                entries.push({ file: item.file.trim(), weight: w });
              }
            }
          }
          if (entries.length === 0) return null;
          return {
            idx,
            priority: Number.isFinite(Number(rule.priority)) ? Math.round(Number(rule.priority)) : 0,
            type: tType,
            biomes,
            tracks: entries,
            gap: parseGap(rule.gap_seconds) || defaultGap,
          };
        })
        .filter(Boolean)
        .sort((a, b) => (b.priority - a.priority) || (a.idx - b.idx));
      this.playlist = { rules: parsedRules };
    } catch (err) {
      console.warn('Could not load soundtrack playlist.json:', err);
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
    const [minD, maxD] = this.nextGapOverride || [this.minDelaySeconds, this.maxDelaySeconds];
    if (maxD <= minD) {
      return minD;
    }
    return minD + Math.random() * (maxD - minD);
  }

  _matchesContext(track, contextCode) {
    const ctxName = CATEGORY_NAMES[contextCode] || 'menu';
    return track.categories.includes(ctxName) || track.categories.includes('uncategorized');
  }

  _chooseFromPlaylist() {
    if (!this.playlist || this.playlist.rules.length === 0) return -1;
    const normBiome = String(this.currentBiome || '').replace(/[\s_-]+/g, '').toLowerCase();
    for (const rule of this.playlist.rules) {
      const matched = rule.type === 'any' || (normBiome && rule.biomes.includes(normBiome));
      if (!matched) continue;
      const pool = [];
      for (const entry of rule.tracks) {
        const ref = entry.file.replace(/\\/g, '/').toLowerCase();
        for (let i = 0; i < this.tracks.length; i++) {
          const fileNorm = this.tracks[i].file.replace(/\\/g, '/').toLowerCase();
          const baseName = fileNorm.split('/').pop();
          if (ref === '*' || fileNorm === ref || baseName === ref) {
            const existing = pool.find((p) => p.idx === i);
            if (existing) existing.weight += entry.weight;
            else pool.push({ idx: i, weight: entry.weight });
          }
        }
      }
      if (pool.length === 0) continue;
      const filtered = pool.length > 1 ? pool.filter((p) => p.idx !== this.lastPlayedIdx) : pool;
      const active = filtered.length > 0 ? filtered : pool;
      const total = active.reduce((acc, p) => acc + p.weight, 0);
      let r = Math.random() * total;
      this.nextGapOverride = rule.gap;
      for (const item of active) {
        r -= item.weight;
        if (r <= 0) return item.idx;
      }
      return active[active.length - 1].idx;
    }
    return -1;
  }

  _chooseNextTrackIdx(contextCode) {
    const playlistIdx = this._chooseFromPlaylist();
    if (playlistIdx >= 0) {
      return playlistIdx;
    }
    this.nextGapOverride = null;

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

    if (game && typeof game.music_biome_name === 'function') {
      this.currentBiome = game.music_biome_name() || '';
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
