import { expect } from 'e2e';
import { test } from './session.ts';

type OnScreen = { title: string; body?: string; requireInteraction?: boolean; tag?: string };

test('the reviewer turns on notifications, hears when a question is ready and when the agent replies, and answering clears the question', async ({
  explore,
  screen,
  browser,
}) => {
  await explore.open();
  await explore.askQuestion();
  await browser.evaluate(() => {
    // Plays the desktop: a notification replaces the one of the same tag, and closing one closes
    // what shows under its tag.
    const page = window as unknown as { onScreen: Array<OnScreen>; Notification: unknown };
    page.onScreen = [];
    page.Notification = class {
      static permission = 'default';
      static async requestPermission() {
        this.permission = 'granted';
        return 'granted';
      }
      onclick: unknown = null;
      tag?: string;
      constructor(title: string, options?: NotificationOptions) {
        this.tag = options?.tag;
        page.onScreen = page.onScreen.filter((shown) => shown.tag !== this.tag);
        page.onScreen.push({ title, body: options?.body, requireInteraction: options?.requireInteraction, tag: this.tag });
      }
      close() {
        page.onScreen = page.onScreen.filter((shown) => shown.tag !== this.tag);
      }
    };
    document.hasFocus = () => false;
  });
  const onScreen = () => browser.evaluate(() => (window as unknown as { onScreen: Array<OnScreen> }).onScreen);
  const shown = (title: string, body: string) => ({ title, body, requireInteraction: true, tag: 'explore' });

  await screen.getByRole('button', 'Round menu').tap();
  const notify = screen.getByRole('button', /^Notify me when the agent finishes/);
  await expect(notify).toHaveAttribute('aria-pressed', 'false');
  await notify.tap();
  await expect(notify).toHaveAttribute('aria-pressed', 'true');

  await explore.retitle("[review] FIX(editor)!: play the agent's work back behind an AI cursor");
  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  expect(await onScreen()).toEqual([]);
  await explore.askQuestion();
  await expect(browser).toHaveTitle(/^Q2 · your turn/);
  expect(await onScreen()).toEqual([shown('Question 2 is ready', "Play the agent's work back behind an AI cursor")]);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  expect(await onScreen()).toEqual([]);

  const body = "iOS keeps the reviewer's draft";
  await explore.retitle(`[wip][review] docs: ${body}`);
  await explore.askQuestion();
  await expect(browser).toHaveTitle(/^Q3 · your turn/);
  expect(await onScreen()).toEqual([shown('Question 3 is ready', body)]);

  await screen.getByRole('button', 'Talk to the agent').tap();
  const chat = screen.getByRole('complementary', 'Conversation with the agent');
  await chat.getByRole('textbox', 'Message to the agent').fill('Why?');
  await chat.getByRole('button', 'Send').tap();
  await expect(chat.getByRole('status')).toContainText('The agent is answering');
  await explore.agentReplies();
  await expect(chat.getByRole('article', 'Reply from the agent')).toBeVisible();
  expect(await onScreen()).toEqual([shown('The agent replied in the chat', body)]);

  await explore.answerInPane();
  await expect(browser).toHaveTitle(/^Agent working/);
  expect(await onScreen()).toEqual([shown('The agent replied in the chat', body)]);
  await browser.evaluate(() => window.dispatchEvent(new PageTransitionEvent('pagehide')));
  expect(await onScreen()).toEqual([]);

  const plain = 'Note: keep the colon of a plain title';
  await explore.retitle(plain);
  await explore.askQuestion();
  await expect(browser).toHaveTitle(/^Q4 · your turn/);
  expect(await onScreen()).toEqual([shown('Question 4 is ready', plain)]);
});
