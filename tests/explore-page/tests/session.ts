import { test as base } from '@e2e-dev/web';

export interface SentAnswer {
  question: string;
  version: number;
  choice: string | null;
  comment: string;
  first_pick?: string;
  drawing_board?: boolean;
}

export interface SentStart {
  others?: true;
  reviewer?: string;
}

export interface QuizAnswers {
  picks?: { item: number; answer: number; correct: boolean }[];
  skipped?: boolean;
}

export interface SentMessage {
  round: string;
  text: string;
  asked_under:
    | { stage: 'question'; question: string; version: number; number: number }
    | { stage: 'design' }
    | { stage: 'conclusion'; conclusion: string }
    | null;
  quote: string | null;
}

export interface Session {
  /** The token of the page's address. */
  readonly token: string;
  /**
   * Opens the page through the address the tool gives the reviewer, with the session's token,
   * then, when given, at `/?{query}`, such as `reconnect-delay=0` (client/socket.js).
   */
  open(query?: string): Promise<void>;
  /**
   * Opens the page at `localhost` in place of `127.0.0.1`, as a reviewer who opens the round on
   * another address: another origin, whose browser storage holds nothing of the first.
   */
  openAtAnotherOrigin(): Promise<void>;
  /** Opens the design screen, at the address the rail's "Design ▾" links to (`#design`). */
  openDesign(): Promise<void>;
  /**
   * Opens the page on its list of past rounds, at the address the pane's "Past rounds on the
   * Explore page" opens (`#past-rounds`).
   */
  openPastRounds(): Promise<void>;
  /**
   * The agent posts its next question: `question` when given, a JSON `Question` of
   * `review_explore`, or else the fixed questions of the standalone server in turn.
   */
  askQuestion(question?: object): Promise<void>;
  /**
   * The agent posts its next fixed question from a turn run-ahead prepared while the reviewer
   * thought about the answer: the agent in the pane continued as the fork that took it.
   */
  askPreparedQuestion(): Promise<void>;
  /**
   * The agent posts its next fixed question from a turn it took itself while run-ahead watched
   * the question: the turn prepared for the answer's choice was not ready yet.
   */
  askNotPreparedQuestion(): Promise<void>;
  /**
   * The agent revises the open question from the round's conversation: `question`, a JSON
   * `Question` of `review_explore` with a higher version, takes its place, with a fixed reason.
   */
  reviseQuestion(question: object): Promise<void>;
  /** The reviewer answers in the pane, and the agent works on its next turn. */
  answerInPane(): Promise<void>;
  /**
   * The reviewer answers with the recommended choice (the first one when none is) after a first
   * pick of another choice, as on a blind question on the page; the agent works on its next turn.
   */
  answerAfterFirstPick(): Promise<void>;
  /** The reviewer cancels the latest answer in the pane: its question waits again. */
  cancelAnswerInPane(): Promise<void>;
  /**
   * The prompt the session sends could not be delivered: the conclusion's implementation
   * request, while the session sends one, or else the prompt of the agent's next turn.
   */
  failDelivery(): Promise<void>;
  /**
   * The agent did not start on the prompt the session sends: the conclusion's implementation
   * request, while the session sends one, or else the prompt of its next turn.
   */
  agentDoesNotStart(): Promise<void>;
  /**
   * The reviewer reopens the review before the prompt the session sends went out: the
   * conclusion's implementation request, while the session sends one, is saved but not sent;
   * or else the agent's next turn stopped.
   */
  reopenBeforeSending(): Promise<void>;
  /**
   * The reviewer reopens the review while the prompt the session sends was being delivered:
   * whether the agent received it is unknown.
   */
  reopenWhileSending(): Promise<void>;
  /** Another reviewer saved a newer round of the review: this one offers only Reset. */
  becomeEarlierRound(): Promise<void>;
  /** The review tool cannot save the reviewer's rounds any more. */
  failStorage(): Promise<void>;
  /** The answers the reviewer sent from the page, in order. */
  answers(): Promise<SentAnswer[]>;
  /** The diagram errors the page reported, each once: what the tool saves with a question. */
  diagramErrors(): Promise<unknown[]>;
  /** The reviewer implements the conclusion in the pane, and the agent receives the request. */
  implementInPane(): Promise<void>;
  /** The agent receives the implementation request the session sends. */
  deliverImplementation(): Promise<void>;
  /** The lists to be implemented that the reviewer sent from the page, in order. */
  implementations(): Promise<string[]>;
  /** The agent stops before its next turn. */
  interrupt(): Promise<void>;
  /** The agent concludes the round with the standalone server's fixed conclusion. */
  conclude(): Promise<void>;
  /** The agent concludes the round with the fixed conclusion and its quiz of two items. */
  concludeWithQuiz(): Promise<void>;
  /** What the reviewer answered of the conclusion's quiz from the page. */
  quiz(): Promise<QuizAnswers>;
  /** The reviewer resets the round in the pane: no round is running. */
  reset(): Promise<void>;
  /**
   * The tool sends the kickoff of the round the reviewer started, from the page or in the pane:
   * the agent works on its first turn.
   */
  sendKickoff(): Promise<void>;
  /** The round the reviewer started could not start: no round is running. */
  failStart(): Promise<void>;
  /** The rounds the reviewer started from the page, in order. */
  starts(): Promise<SentStart[]>;
  /** The reviewer marks every changed line as reviewed: nothing is left to review. */
  reviewEverything(): Promise<void>;
  /** Sets the pane's "Whose change" choice for the next round. */
  setStartAuthor(others: boolean): Promise<void>;
  /** The reviewer marks three more lines of the change by hand; the round stays where it is. */
  markByHand(): Promise<void>;
  /**
   * The other actions the reviewer took on the page to recover or close the round, by name, in
   * order: `stop`, `retry`, `cancel-answer`, `reset`, `cancel-implementation`,
   * `resend-implementation`, and `retry-messages`, the chat's Retry.
   */
  actions(): Promise<string[]>;
  /**
   * The page stops following the round, as a page whose socket does not get the tool's
   * messages: it keeps showing the round as it was until the reviewer acts on it. The gallery
   * holds the page, then moves the round, to show the refusal of an action the round moved past
   * (`refused` in gallery/states.ts).
   */
  holdPage(): Promise<void>;
  /**
   * The reviewer restarts: the page's socket closes, and the page cannot open another one until
   * `reviewerBack()`. The round stays where it is, and the test may move it meanwhile.
   */
  restartReviewer(): Promise<void>;
  /** The restarted reviewer is back: the page opens its socket again. */
  reviewerBack(): Promise<void>;
  /**
   * The agent replies, with the server's fixed reply (`CHAT_REPLY`), to the reviewer's latest
   * message in the round's conversation.
   */
  agentReplies(): Promise<void>;
  /**
   * The agent replies as with `agentReplies`, with a reply wider than the chat at its
   * narrowest: a table of five columns and a block of code with long lines.
   */
  agentRepliesWide(): Promise<void>;
  /** The agent replies as with `agentReplies`, with a reply that holds a sequence diagram. */
  agentRepliesWithDiagram(): Promise<void>;
  /** The wakeup for the reviewer's waiting messages did not reach the agent. */
  messagesNotDelivered(): Promise<void>;
  /** The messages the reviewer sent from the chat, in order. */
  messages(): Promise<SentMessage[]>;
  /** The change under review takes this title, as its commit subject could read. */
  retitle(title: string): Promise<void>;
}

export const CHAT_REPLY = 'The draft lives in the round';

async function control(baseUrl: string | undefined, path: string, body?: object): Promise<Response> {
  const response = await fetch(new URL(path, baseUrl), {
    method: 'POST',
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`POST ${path}: ${response.status} ${await response.text()}`);
  return response;
}

export interface SessionPage {
  open(path: string): Promise<unknown>;
}

export type DataSet = 'short' | 'rich';

export async function openSession(baseUrl: string | undefined, page: SessionPage, data?: DataSet): Promise<Session> {
  const request = data === undefined ? undefined : { data };
  const { token } = (await (await control(baseUrl, '/test/sessions', request)).json()) as { token: string };
  const step = async (name: string, body?: object) => {
    await control(baseUrl, `/test/sessions/${token}/${name}`, body);
  };
  const read = async <T>(name: string): Promise<T> => {
    const response = await fetch(new URL(`/test/sessions/${token}/${name}`, baseUrl));
    if (!response.ok) throw new Error(`GET ${name}: ${response.status}`);
    return (await response.json()) as T;
  };
  return {
    token,
    open: async (query?: string) => {
      await page.open(`/?token=${token}`);
      if (query) await page.open(`/?${query}`);
    },
    openAtAnotherOrigin: async () => {
      const address = new URL(`/?token=${token}`, baseUrl);
      address.hostname = 'localhost';
      await page.open(address.href);
    },
    openDesign: async () => {
      await page.open(`/?token=${token}#design`);
    },
    openPastRounds: async () => {
      await page.open(`/?token=${token}#past-rounds`);
    },
    askQuestion: (question?: object) => step('question', question),
    askPreparedQuestion: () => step('question-prepared'),
    askNotPreparedQuestion: () => step('question-not-prepared'),
    reviseQuestion: (question: object) => step('revise', question),
    answerInPane: () => step('answer'),
    answerAfterFirstPick: () => step('answer-after-first-pick'),
    cancelAnswerInPane: () => step('cancel'),
    failDelivery: () => step('fail'),
    agentDoesNotStart: () => step('not-started'),
    reopenBeforeSending: () => step('reopen-unsent'),
    reopenWhileSending: () => step('reopen-sending'),
    becomeEarlierRound: () => step('earlier'),
    failStorage: () => step('fail-storage'),
    answers: () => read<SentAnswer[]>('answers'),
    diagramErrors: () => read<unknown[]>('diagram-errors'),
    implementInPane: () => step('implement'),
    deliverImplementation: () => step('deliver'),
    implementations: () => read<string[]>('implementations'),
    interrupt: () => step('interrupt'),
    conclude: () => step('conclude'),
    concludeWithQuiz: () => step('conclude-with-quiz'),
    quiz: () => read<QuizAnswers>('quiz'),
    reset: () => step('reset'),
    sendKickoff: () => step('kickoff'),
    failStart: () => step('fail-start'),
    starts: () => read<SentStart[]>('starts'),
    reviewEverything: () => step('review-everything'),
    setStartAuthor: (others: boolean) => step('start-author', { others }),
    markByHand: () => step('mark-by-hand'),
    actions: () => read<string[]>('actions'),
    holdPage: () => step('hold'),
    restartReviewer: () => step('restart'),
    reviewerBack: () => step('back'),
    agentReplies: () => step('agent-replies'),
    agentRepliesWide: () => step('agent-replies-wide'),
    agentRepliesWithDiagram: () => step('agent-replies-with-diagram'),
    messagesNotDelivered: () => step('messages-not-delivered'),
    messages: () => read<SentMessage[]>('messages'),
    retitle: (title: string) => step('retitle', { title }),
  };
}

export const test = base.extend<{ explore: Session }>({
  explore: async ({ app }, use) => {
    const page: SessionPage = { open: (path) => app.open(path) };
    await use(await openSession(app.baseUrl, page, 'short'));
  },
});
