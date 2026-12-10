/** @import { StatusCard } from "./types.ts" */

import { forgetFlag, readFlag } from './prefs.js';

const BROWSER_KEY = 'explore-sound';
const MAX_RESUME_WAIT_MS = 500;
const CHIME = [
  { frequency: 587.33, offset: 0, duration: 0.24, peak: 0.14 },
  { frequency: 880, offset: 0.095, duration: 0.34, peak: 0.14 },
];

/** @typedef {'on' | 'off' | 'unavailable'} SoundState */

export class Sound {
  /**
   * @param {() => void} changed
   * @param {(on: boolean) => Promise<StatusCard | null>} save
   */
  constructor(changed, save) {
    this.changed = changed;
    this.save = save;
    this.saved = false;
    this.enabled = false;
    this.saving = 0;
    /** @type {Promise<StatusCard | null>} */
    this.queue = Promise.resolve(null);
    this.carried = false;
    /** @type {AudioContext | null} */
    this.context = null;
    this.listening = false;
    this.onGesture = () => this.unlock();
  }

  /** @param {boolean} saved */
  update(saved) {
    this.saved = saved;
    if (!this.carried) {
      this.carried = true;
      if (readFlag(BROWSER_KEY) && !saved) {
        this.turn(true);
        void this.persist().then((refused) => {
          if (!refused) forgetFlag(BROWSER_KEY);
        });
        return;
      }
      forgetFlag(BROWSER_KEY);
    }
    if (this.saving === 0) this.follow();
  }

  follow() {
    if (this.enabled === this.saved) return false;
    this.turn(this.saved);
    return true;
  }

  /** @param {boolean} on */
  turn(on) {
    this.enabled = on;
    if (on) this.watchGestures();
    else this.stopWatching();
  }

  /** @returns {SoundState} */
  state() {
    if (!audioContextClass()) return 'unavailable';
    return this.enabled ? 'on' : 'off';
  }

  /** @returns {Promise<StatusCard | null>} */
  async toggle() {
    if (this.state() === 'unavailable') return null;
    this.turn(!this.enabled);
    this.play();
    const saving = this.persist();
    this.changed();
    return saving;
  }

  /** @returns {Promise<StatusCard | null>} */
  async persist() {
    const on = this.enabled;
    this.saving += 1;
    const saved = this.queue.then(() => this.save(on));
    this.queue = saved.catch(() => null);
    try {
      return await saved;
    } finally {
      this.saving -= 1;
      if (this.saving === 0 && this.follow()) this.changed();
    }
  }

  play() {
    if (!this.enabled) return;
    const context = this.ensureContext();
    if (!context) return;
    if (context.state === 'running') {
      this.stopWatching();
      playChime(context);
      return;
    }
    this.watchGestures();
    const started = Date.now();
    this.resume(context, () => {
      if (this.enabled && context === this.context && Date.now() - started < MAX_RESUME_WAIT_MS) {
        playChime(context);
      }
    });
  }

  unlock() {
    if (!this.enabled) {
      this.stopWatching();
      return;
    }
    const context = this.ensureContext();
    if (!context || context.state === 'running') {
      this.stopWatching();
      return;
    }
    this.resume(context);
  }

  /**
   * @param {AudioContext} context
   * @param {() => void} [onResumed]
   */
  resume(context, onResumed) {
    try {
      context.resume().then(
        () => {
          if (context === this.context && context.state === 'running') this.stopWatching();
          onResumed?.();
        },
        () => {},
      );
    } catch {
    }
  }

  watchGestures() {
    if (this.listening || !audioContextClass()) return;
    this.listening = true;
    document.addEventListener('pointerdown', this.onGesture, { passive: true });
    document.addEventListener('keydown', this.onGesture, { passive: true });
  }

  stopWatching() {
    if (!this.listening) return;
    this.listening = false;
    document.removeEventListener('pointerdown', this.onGesture);
    document.removeEventListener('keydown', this.onGesture);
  }

  ensureContext() {
    const Audio = audioContextClass();
    if (!Audio) return null;
    if (!this.context || this.context.state === 'closed') {
      try {
        this.context = new Audio();
      } catch {
        return null;
      }
    }
    return this.context;
  }
}

/** @returns {typeof AudioContext | null} */
function audioContextClass() {
  const host = /** @type {Window & { AudioContext?: typeof AudioContext, webkitAudioContext?: typeof AudioContext }} */ (window);
  return host.AudioContext ?? host.webkitAudioContext ?? null;
}

/** @param {AudioContext} context */
function playChime(context) {
  try {
    const start = context.currentTime + 0.01;
    for (const note of CHIME) {
      const oscillator = context.createOscillator();
      const gain = context.createGain();
      oscillator.type = 'sine';
      oscillator.frequency.setValueAtTime(note.frequency, start + note.offset);
      gain.gain.setValueAtTime(0.0001, start + note.offset);
      gain.gain.linearRampToValueAtTime(note.peak, start + note.offset + 0.012);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + note.offset + note.duration);
      oscillator.connect(gain);
      gain.connect(context.destination);
      oscillator.start(start + note.offset);
      oscillator.stop(start + note.offset + note.duration + 0.02);
    }
  } catch {
  }
}
