import { expect } from 'e2e';
import { test } from './session.ts';

test('the reviewer starts a round, reads its design, then goes on to question 1', async ({ explore, screen }) => {
  await explore.open();
  await explore.reset();

  await screen.getByRole('button', 'Start').tap();
  await expect(screen.getByRole('status')).toContainText('Preparing the round');
  expect(await explore.starts()).toEqual([{}]);

  await explore.sendKickoff();
  await expect(screen.getByRole('status')).toContainText('The agent is working');
  await explore.askQuestion();
  const design = screen.getByRole('region', 'Design of the change');
  await expect(design).toBeVisible();
  await expect(screen.getByRole('region', 'Question 1')).toBeHidden();

  await design.getByRole('link', 'Go to question 1').tap();
  await expect(screen.getByRole('region', 'Question 1')).toBeVisible();
  await expect(design).toBeHidden();
});

test("the reviewer starts a round on someone else's change, which ends in a review to post", async ({
  explore,
  screen,
}) => {
  await explore.open();
  await explore.reset();

  await screen.getByRole('radio', /^Someone else/).check();
  await screen.getByRole('textbox', /^Your name/).fill('  Viktor  ');
  await screen.getByRole('button', 'Start').tap();
  await expect(screen.getByRole('status')).toContainText('Preparing the round');
  expect(await explore.starts()).toEqual([{ others: true, reviewer: 'Viktor' }]);

  await explore.sendKickoff();
  await explore.askQuestion();
  await explore.answerInPane();
  await explore.conclude();
  const review = screen.getByRole('region', 'Review to post');
  await expect(review.getByRole('button', 'Post review')).toBeVisible();
});

test('the start screen follows the pane choice for whose change it is', async ({ explore, screen }) => {
  await explore.reset();
  await explore.setStartAuthor(true);
  await explore.open();

  await expect(screen.getByRole('radio', /^Someone else/)).toBeChecked();
  await expect(screen.getByRole('textbox', /^Your name/)).toBeVisible();

  await explore.setStartAuthor(false);
  await expect(screen.getByRole('radio', 'Mine')).toBeChecked();

  await explore.setStartAuthor(true);
  await expect(screen.getByRole('radio', /^Someone else/)).toBeChecked();
  await screen.getByRole('button', 'Start').tap();
  await expect(screen.getByRole('status')).toContainText('Preparing the round');
  expect(await explore.starts()).toEqual([{ others: true }]);
});
