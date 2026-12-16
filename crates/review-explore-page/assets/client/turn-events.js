/** @import { LiveRoundView, LiveTurnState, PageView } from "./types.ts" */

/**
 * What the page tells the reviewer about: the end of the agent's turn, which the reviewer's
 * answer settles, or a reply in the chat, which the answer does not.
 * @typedef {{ text: string, about: 'turn' | 'reply' }} TurnEvent
 */

export class TurnEvents {
  constructor() {
    /** @type {LiveRoundView | null} */
    this.last = null;
    /** @type {Set<string> | null} */
    this.replies = null;
  }

  /**
   * @param {PageView} view
   * @returns {TurnEvent | null}
   */
  update(view) {
    const live = view.live;
    const last = this.last;
    this.last = live;

    const sameRound = last !== null && live.round === last.round;
    if (!sameRound) {
      this.replies = null;
    }
    let added = 0;
    if (live.agent_replies !== null) {
      if (this.replies === null) {
        this.replies = new Set(live.agent_replies);
      } else {
        for (const id of live.agent_replies) {
          if (this.replies.has(id)) continue;
          this.replies.add(id);
          added += 1;
        }
      }
    }

    if (!last || !sameRound) return null;
    const finished = turnEnd(last.state, live.state);
    if (finished) return { text: finished, about: 'turn' };
    return added > 0 ? { text: replied(added), about: 'reply' } : null;
  }
}

/**
 * @param {LiveTurnState} previous
 * @param {LiveTurnState} current
 * @returns {string | null}
 */
function turnEnd(previous, current) {
  if (previous.kind === 'working') {
    switch (current.kind) {
      case 'question':
        return current.answer_cancelled ? null : `Question ${current.number} is ready`;
      case 'conclusion':
        return current.answer_cancelled ? null : 'The conclusion is ready';
      case 'retry_needed':
        return 'The agent stopped: the round needs a retry';
      default:
        return null;
    }
  }
  if (
    previous.kind === 'question' &&
    current.kind === 'question' &&
    current.id === previous.id &&
    current.version > previous.version
  ) {
    return `Question ${current.number} is ready`;
  }
  return null;
}

/** @param {number} count */
function replied(count) {
  return count === 1 ? 'The agent replied in the chat' : `The agent replied ${count} times in the chat`;
}
