/** @import { MarkTally, StartView, ReviewName } from "./types.ts" */

import { h } from './dom.js';
import { keep, keepDraft, kept } from './drafts.js';
import { changeSize, fileCount } from './change-size.js';
import { revisionCode, revisionText } from './revision.js';

/**
 * @param {StartView} start
 * @param {ReviewName | null} review
 * @param {MarkTally | null} tally
 */
export function startCover(start, review, tally) {
  const whose = () => {
    const paneValue = start.others ? 'others' : 'mine';
    if (kept('start:whose-pane') !== paneValue) {
      keep('start:whose-pane', paneValue);
      keep('start:whose', null);
    }
    const others = (kept('start:whose') ?? paneValue) === 'others';
    const name = keepDraft(
      h('input', { type: 'text', name: 'reviewer', autocomplete: 'name', maxlength: 80 }),
      'start:reviewer',
      '',
    );
    const named = h('label', { class: 'start-name', hidden: !others }, 'Your name, for the agent · optional', name);
    const option = (/** @type {string} */ value, /** @type {string} */ label) =>
      h(
        'label',
        { class: 'start-whose-option' },
        h('input', {
          type: 'radio',
          name: 'whose',
          value,
          'data-focus-key': `start-whose-${value}`,
          checked: (value === 'others') === others,
          onchange: () => {
            keep('start:whose', value);
            named.hidden = value !== 'others';
          },
        }),
        label,
      );
    return h(
      'fieldset',
      { class: 'start-whose' },
      h('legend', { class: 'eyebrow' }, 'Whose change'),
      option('mine', 'Mine'),
      option('others', "Someone else's: learn it, then review it for its author"),
      named,
    );
  };
  return h(
    'section',
    { class: 'start-cover' },
    start.idle ? h('p', { class: 'eyebrow', role: 'status' }, 'No round is running') : null,
    review ? h('h1', {}, review.title || revisionText(review.revision)) : null,
    review
      ? h(
          'p',
          { class: 'meta' },
          revisionCode(review.revision),
          ' in ',
          h('code', {}, review.repository),
          tally && tally.files.length > 0 ? [' · ', changeSize(tally), ` in ${fileCount(tally.files.length)}`] : null,
        )
      : null,
    h(
      'form',
      { class: 'start', 'data-method': 'start' },
      h('input', { type: 'hidden', name: 'start', value: start.start }),
      whose(),
      h(
        'div',
        { class: 'start-choice' },
        h(
          'button',
          {
            class: 'button primary block',
            type: 'submit',
            'aria-describedby': start.block ?? 'start-about',
            disabled: start.block !== null,
            'data-blocked': start.block !== null ? 'true' : null,
          },
          'Start',
        ),
        h(
          'p',
          { class: 'hint', id: 'start-about' },
          'The agent beside the review pane explains the design, then asks one question at a time. An agent that herdr-bowtie started keeps its session; Claude Code that you opened yourself starts a new conversation.',
        ),
      ),
    ),
  );
}
