import { expect } from 'e2e';
import { test } from './session.ts';

type EvalBrowser = { evaluate<T>(fn: () => T): Promise<T> };

const REVISED_Q3 = {
  id: 'keep-draft',
  version: 2,
  topic: 'drafts',
  text: 'Should a reopened round keep one draft per question?',
  rationale: null,
  visual: null,
  alternatives: [
    { id: 'keep', text: 'Keep one draft per question', outcome: 'accepted', recommendation: null },
    { id: 'discard', text: 'Discard every draft', outcome: 'needs_follow_up', recommendation: null },
  ],
  evidence: [],
  assessments: null,
};

async function stubAudio(browser: EvalBrowser) {
  await browser.evaluate(() => {
    const page = window as unknown as {
      chimes: number;
      chimeMark: number;
      onChime: (() => void) | null;
      AudioContext: unknown;
    };
    page.chimes = 0;
    page.chimeMark = 0;
    page.onChime = null;
    let playing = false;
    page.AudioContext = class {
      state = 'suspended';
      currentTime = 0;
      destination = {};
      async resume() {
        this.state = 'running';
      }
      createOscillator() {
        return {
          type: 'sine',
          frequency: { setValueAtTime() {} },
          connect() {},
          start() {
            if (!playing) {
              playing = true;
              page.chimes += 1;
              const notify = page.onChime;
              if (notify) {
                page.onChime = null;
                notify();
              }
              queueMicrotask(() => {
                playing = false;
              });
            }
          },
          stop() {},
        };
      }
      createGain() {
        return {
          gain: {
            setValueAtTime() {},
            linearRampToValueAtTime() {},
            exponentialRampToValueAtTime() {},
          },
          connect() {},
        };
      }
    };
  });
}

function chimes(browser: EvalBrowser): Promise<number> {
  return browser.evaluate(() => (window as unknown as { chimes: number }).chimes);
}

async function markChimes(browser: EvalBrowser) {
  await browser.evaluate(() => {
    const page = window as unknown as { chimes: number; chimeMark: number };
    page.chimeMark = page.chimes;
  });
}

async function nextChime(browser: EvalBrowser) {
  await browser.evaluate(
    () =>
      new Promise<void>((resolve) => {
        const page = window as unknown as {
          chimes: number;
          chimeMark: number;
          onChime: (() => void) | null;
        };
        if (page.chimes > page.chimeMark) {
          resolve();
          return;
        }
        page.onChime = resolve;
      }),
  );
}

test('the reviewer turns on the sound, hears each finished turn while focused, and keeps the choice on another address and across reloads', async ({
  explore,
  screen,
  browser,
}) => {
  await explore.open();
  await explore.askQuestion();
  await stubAudio(browser);

  await screen.getByRole('button', 'Round menu').tap();
  const sound = screen.getByRole('button', /^Sound when the agent finishes/);
  await expect(sound).toHaveAttribute('aria-pressed', 'false');
  await expect(sound).toContainText('off');

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.askQuestion();
  await expect(browser).toHaveTitle(/^Q2 · your turn/);
  expect(await chimes(browser)).toBe(0);

  await sound.tap();
  await expect(sound).toHaveAttribute('aria-pressed', 'true');
  await expect(sound).toContainText('on');
  expect(await chimes(browser)).toBe(1);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.askQuestion({ ...REVISED_Q3, version: 1 });
  await expect(browser).toHaveTitle(/^Q3 · your turn/);
  expect(await chimes(browser)).toBe(2);

  await explore.reviseQuestion(REVISED_Q3);
  await expect(screen.getByRole('region', 'Question 3')).toContainText(
    'Should a reopened round keep one draft per question?',
  );
  expect(await chimes(browser)).toBe(3);

  await screen.getByRole('button', 'Talk to the agent').tap();
  const chat = screen.getByRole('complementary', 'Conversation with the agent');
  await chat.getByRole('textbox', 'Message to the agent').fill('Why?');
  await chat.getByRole('button', 'Send').tap();
  await expect(chat.getByRole('status')).toContainText('The agent is answering');
  await explore.agentReplies();
  await expect(chat.getByRole('article', 'Reply from the agent')).toBeVisible();
  expect(await chimes(browser)).toBe(4);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.conclude();
  await expect(browser).toHaveTitle(/^Conclusion/);
  expect(await chimes(browser)).toBe(5);

  await explore.openAtAnotherOrigin();
  await expect(browser).toHaveTitle(/^Conclusion/);
  await stubAudio(browser);
  await screen.getByRole('button', 'Round menu').tap();
  await expect(sound).toHaveAttribute('aria-pressed', 'true');
  await expect(sound).toContainText('on');
  expect(await chimes(browser)).toBe(0);

  await sound.tap();
  await expect(sound).toHaveAttribute('aria-pressed', 'false');
  await expect(sound).toContainText('off');
  expect(await chimes(browser)).toBe(0);

  await explore.agentReplies();
  await expect(browser).toHaveTitle(/^\(1\) Conclusion/);
  expect(await chimes(browser)).toBe(0);

  await browser.reload();
  await expect(browser).toHaveTitle(/^\(1\) Conclusion/);
  await screen.getByRole('button', 'Round menu').tap();
  await expect(sound).toHaveAttribute('aria-pressed', 'false');
  await expect(sound).toContainText('off');
});

test('cancelling an answer, pausing a turn, or browsing a past round stays quiet, while a failed turn and live turns behind a past round chime', async ({
  explore,
  screen,
  browser,
}) => {
  await browser.setViewport({ width: 1280, height: 800 });
  await explore.open();
  await explore.askQuestion();
  await stubAudio(browser);

  await screen.getByRole('button', 'Round menu').tap();
  await screen.getByRole('button', /^Sound when the agent finishes/).tap();
  await screen.getByRole('button', 'Round menu').tap();
  expect(await chimes(browser)).toBe(1);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.cancelAnswerInPane();
  await expect(browser).toHaveTitle(/^Q1 · your turn/);
  expect(await chimes(browser)).toBe(1);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.interrupt();
  await expect(browser).toHaveTitle(/^Retry needed/);
  expect(await chimes(browser)).toBe(1);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.failDelivery();
  await expect(browser).toHaveTitle(/^Retry needed/);
  expect(await chimes(browser)).toBe(2);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await explore.askQuestion();
  await expect(browser).toHaveTitle(/^Q2 · your turn/);
  expect(await chimes(browser)).toBe(3);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  await screen.getByRole('navigation', 'Round').getByRole('link', 'Q1').tap();
  const earlier = screen.getByRole('region', 'Question 1 · answered');
  await earlier.getByText('Cancel this answer…').tap();
  await earlier.getByRole('button', 'Confirm: cancel from this answer').tap();
  await expect(browser).toHaveTitle(/^Q1 · your turn/);
  expect(await chimes(browser)).toBe(3);

  await screen.getByRole('button', 'Talk to the agent').tap();
  const chat = screen.getByRole('complementary', 'Conversation with the agent');
  await chat.getByRole('textbox', 'Message to the agent').fill('Why?');
  await chat.getByRole('button', 'Send').tap();
  await expect(chat.getByRole('status')).toContainText('The agent is answering');

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);

  await screen.getByRole('button', 'Round menu').tap();
  await screen.getByRole('button', /^Past rounds/).tap();
  const list = screen.getByRole('navigation', 'Past rounds');
  await list.getByRole('link').first().tap();
  const banner = screen.getByRole('region', 'Past round');
  await expect(banner).toBeVisible();
  expect(await chimes(browser)).toBe(3);

  await explore.interrupt();
  await expect(banner).toContainText('The current round waits for you.');
  expect(await chimes(browser)).toBe(3);

  await explore.answerInPane();
  await expect(banner).not.toContainText('The current round waits for you.');
  await explore.cancelAnswerInPane();
  await expect(banner).toContainText('The current round waits for you.');
  expect(await chimes(browser)).toBe(3);

  await markChimes(browser);
  await explore.agentReplies();
  await nextChime(browser);
  expect(await chimes(browser)).toBe(4);

  await explore.answerInPane();
  await expect(banner).not.toContainText('The current round waits for you.');

  await explore.askQuestion();
  await expect(banner).toContainText('The current round waits for you.');
  expect(await chimes(browser)).toBe(5);

  await banner.getByRole('link', 'Back to the current round').tap();
  await expect(banner).toBeHidden();
  await expect(browser).toHaveTitle(/^\(1\) Q2 · your turn/);
  expect(await chimes(browser)).toBe(5);
});
