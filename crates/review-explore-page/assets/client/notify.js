/** @import { LiveRoundView, PageView } from "./types.ts" */
/** @import { TurnEvent } from "./turn-events.js" */

import { readFlag, writeFlag } from './prefs.js';
import { revisionText } from './revision.js';

const KEY = 'explore-notify';

/** @typedef {'on' | 'off' | 'blocked' | 'unavailable'} NotifyState */

export class Notifier {
  /** @param {() => void} changed */
  constructor(changed) {
    this.changed = changed;
    this.wanted = readFlag(KEY);
    /** @type {{ notification: Notification, turn: string | null } | null} */
    this.shown = null;
    // Chrome keeps a notification on screen after its page goes, where no page can close it.
    window.addEventListener('pagehide', () => this.shown?.notification.close());
  }

  /** @returns {NotifyState} */
  state() {
    // Browsers offer notifications to secure pages only.
    if (!('Notification' in window) || !window.isSecureContext) return 'unavailable';
    if (Notification.permission === 'denied') return 'blocked';
    return this.wanted && Notification.permission === 'granted' ? 'on' : 'off';
  }

  async toggle() {
    const state = this.state();
    if (state === 'unavailable' || state === 'blocked') return;
    this.wanted = state === 'off';
    if (this.wanted && Notification.permission === 'default') {
      this.wanted = (await Notification.requestPermission()) === 'granted';
    }
    writeFlag(KEY, this.wanted);
    this.changed();
  }

  /**
   * @param {TurnEvent | null} event
   * @param {PageView} view
   */
  update(event, view) {
    const turn = liveTurnKey(view.live);
    if (this.shown?.turn && this.shown.turn !== turn) {
      this.shown.notification.close();
      this.shown = null;
    }
    if (event === null || this.state() !== 'on' || document.hasFocus()) return;
    const body = view.review ? plainTitle(view.review.title) || revisionText(view.review.revision) : '';
    const notification = new Notification(event.text, { body, tag: 'explore', requireInteraction: true });
    notification.onclick = () => {
      window.focus();
      notification.close();
    };
    // A reply replaces the turn's notification under the same tag, and no answer settles it.
    this.shown = { notification, turn: event.about === 'turn' ? turn : null };
  }
}

/** @param {LiveRoundView} live */
function liveTurnKey(live) {
  const state = live.state;
  return `${live.round}:${state.kind}:${state.kind === 'question' ? state.id : ''}`;
}

/** @param {string} title */
function plainTitle(title) {
  const plain = title
    .trim()
    .replace(/^(\[[^\]]*\]\s*)+/, '')
    .replace(/^(build|chore|ci|docs|feat|fix|perf|refactor|revert|style|test)(\([^)]*\))?!?:\s+/i, '');
  const word = plain.split(/\s/, 1)[0];
  return word === word.toLowerCase() ? plain.charAt(0).toUpperCase() + plain.slice(1) : plain;
}
