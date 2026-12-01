// Real-time HTML5 Web Audio API bridge pumping stereo 48 kHz chunks from Rust's AudioMixer.

const SAMPLE_RATE = 48000;
const CHUNK_FRAMES = 1024;
const LOOKAHEAD_SECONDS = 0.085;

export class WebAudioPlayer {
  constructor() {
    this.ctx = null;
    this.gainNode = null;
    this.nextPlayTime = 0;
    this.muted = false;
  }

  unlock() {
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return false;

    if (!this.ctx) {
      this.ctx = new AudioCtx({ sampleRate: SAMPLE_RATE });
      this.gainNode = this.ctx.createGain();
      this.gainNode.gain.value = this.muted ? 0.0 : 1.0;
      this.gainNode.connect(this.ctx.destination);
      this.nextPlayTime = this.ctx.currentTime + 0.02;
    }

    if (this.ctx.state === 'suspended') {
      const res = this.ctx.resume();
      if (res && typeof res.catch === 'function') {
        res.catch(() => {});
      }
    }
    return true;
  }

  setMuted(muted) {
    this.muted = Boolean(muted);
    if (this.gainNode && this.ctx) {
      this.gainNode.gain.setValueAtTime(this.muted ? 0.0 : 1.0, this.ctx.currentTime);
    }
  }

  suspend() {
    if (this.ctx && this.ctx.state === 'running') {
      const res = this.ctx.suspend();
      if (res && typeof res.catch === 'function') {
        res.catch(() => {});
      }
    }
  }

  resume() {
    if (this.ctx && this.ctx.state === 'suspended') {
      this.nextPlayTime = this.ctx.currentTime + 0.02;
      const res = this.ctx.resume();
      if (res && typeof res.catch === 'function') {
        res.catch(() => {});
      }
    }
  }

  pump(game, wasmMemory) {
    if (!this.ctx || !this.gainNode || this.ctx.state !== 'running' || this.muted) {
      return;
    }

    const now = this.ctx.currentTime;
    if (this.nextPlayTime < now) {
      this.nextPlayTime = now + 0.015;
    }

    const chunkDuration = CHUNK_FRAMES / this.ctx.sampleRate;
    let maxIterations = 4;

    while (this.nextPlayTime < now + LOOKAHEAD_SECONDS && maxIterations > 0) {
      maxIterations--;
      const sampleCount = game.mix_audio_chunk();
      if (!sampleCount || sampleCount < CHUNK_FRAMES * 2) {
        break;
      }

      const ptr = game.get_audio_ptr();
      const interleaved = new Float32Array(wasmMemory.buffer, ptr, sampleCount);
      const buffer = this.ctx.createBuffer(2, CHUNK_FRAMES, this.ctx.sampleRate);
      const left = buffer.getChannelData(0);
      const right = buffer.getChannelData(1);

      for (let i = 0; i < CHUNK_FRAMES; i++) {
        left[i] = interleaved[i * 2];
        right[i] = interleaved[i * 2 + 1];
      }

      const src = this.ctx.createBufferSource();
      src.buffer = buffer;
      src.connect(this.gainNode);
      src.start(this.nextPlayTime);
      this.nextPlayTime += chunkDuration;
    }
  }
}
