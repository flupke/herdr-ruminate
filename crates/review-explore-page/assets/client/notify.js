/** @import { PageView } from "./types.ts" */

import { readFlag, writeFlag } from './prefs.js';
import { revisionText } from './revision.js';

const KEY = 'explore-notify';

/** @typedef {'on' | 'off' | 'blocked' | 'unavailable'} NotifyState */

export class Notifier {
  /** @param {() => void} changed */
  constructor(changed) {
    this.changed = changed;
    this.wanted = readFlag(KEY);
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
   * @param {string} what
   * @param {PageView} view
   */
  notify(what, view) {
    if (this.state() !== 'on' || document.hasFocus()) return;
    const review = view.review ? view.review.title || revisionText(view.review.revision) : 'Explore';
    const notification = new Notification(what, { body: review, tag: 'explore', requireInteraction: true });
    notification.onclick = () => {
      window.focus();
      notification.close();
    };
  }
}
