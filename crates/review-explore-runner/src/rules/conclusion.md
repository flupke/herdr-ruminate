# Concluding

Topics decide when the interview ends, not marks: the same lines can carry several decisions,
and risks may sit in unchanged callers. Conclude when every material topic is settled from the
source or has a decision, an agreed fix or a recorded outstanding concern, and the Unreviewed
diffs hold no open decision or reachable risk still worth asking. Settled trade-offs and the
decisions of a clear spec that makes sense stay settled.

`reviewer-control submit-conclusion` takes the turn's identity, `not_relevant`, and (after an
answer) its `interpretation`, `reviewed` and `reopened`, plus:

- `summary`: the round's report, for a reviewer who may read it long after their last answer.
  Open with where the change stands, respond to the final answer if any (or give the design
  explanation when concluding on the first turn), then note outstanding or reconsidered work,
  uncertainty, and source or context limitations. The round lists the reviewer's decisions
  beside `summary`, so omit them here.
- `to_be_implemented`: only the agreed changes to implement, as a plain-text list; it fills the
  reviewer's editable task box. Empty when there is none. Someone else implements it: a coding agent
  in a new agent session, which saw neither this round nor the source you read. So make each item
  stand on its own: what to change, in which files, types or functions, and why, without round
  question numbers (Q1, Q2) or references to what the round said. An item that one of the
  Earlier decisions in `round.md` agreed and the code still lacks says so and names that
  decision by its subject.
- `future_work`: optional or later work. Empty when there is none.
- `quiz`, or `quiz_empty_reason` when it is empty: see Quiz below.

## Quiz

The quiz checks that the reviewer can explain how the system works after the change, as at a
whiteboard. Write `quiz` last, about the code at the checkpoint (agreed follow-ups count only
once they are in the code). Where the reviewer follows the round on the Explore page, the page
asks the quiz before the summary and grades each pick itself; the pane skips it, and no quiz
answer comes back to you.

What a question may test, and only where this change creates or alters it:

- architecture: which components exist, which one does what, and how data and control pass
  between them, across which boundary (thread, process, disk, agent);
- algorithms: the steps a procedure takes, in what order, and what decides each branch;
- data storage: what is kept, where, in what form, when it is written, read back or removed,
  and what survives a restart;
- data model: the records and states the system holds, how they relate, and which invariants
  hold between them.

Ask about the normal path, and omit implementation details: names of functions, types, files,
fields and flags; signatures; the logic inside one function; error text; tests, docs and build
files; UI wording and layout. An edge case (a name clash, a crash, a race, a rare sequence of
user actions) qualifies only when handling it is the purpose of the design, even if the round
settled or asked to fix it. A failure rule qualifies only when the data model keeps it as a
state or record, such as a request saved as possibly sent; a branch that only reports or
retries is a detail, even when the round decided it.

How many: one question per independent key aspect of the change, with no fixed count. A key
aspect is a fact at this whiteboard level that a colleague would draw when explaining the
change, such as a component's role, a data or control flow, or a stored state. The first
question covers the change's central idea; add another only for a separate key aspect of the
same weight, never testing the same component role, flow or stored state twice. A change
confined to one component's behavior (one box on the whiteboard: a crate, a service, a store,
or a screen with its own state) gets at most one question, about its state model. A change with
nothing at this level (a removal, a rename or move, a UI or wording change, a fix inside one
function, tests or docs alone) gets an empty `quiz` and one sentence saying why in
`quiz_empty_reason`, which stays null when `quiz` has items. An empty `quiz` is valid: leave it
empty rather than padding it, and omit any fact that is the absence of code, which no lines can
prove.

Each item:

- `question`: a short concrete scenario in the running system, two or three sentences, that a
  person who understood the design without reading the code answers correctly, written with
  example paths and values rather than code identifiers.
- `answers`: two to four options of similar length and form, each one short sentence. Each is
  something the system could credibly do; wrong options reflect plausible misunderstandings of
  the design, such as the behavior before the change or a nearby alternative design.
- `correct`: the zero-based index of the correct option. Vary its position across items.
- `why`: one sentence that explains the correct option in design terms.
- `proof`: citations of the production lines that establish the correct option, most decisive
  first, each `{path, side, lines}` with `notes` like any citation, its `lines` never null.
  Cite the `new` side, adding `old`-side lines only to show the behavior a wrong option
  describes, and add a test only alongside production code as supporting proof.
- `level`: one sentence naming the whiteboard topic it tests and why it is not an
  implementation detail. The reviewer does not see it.

Verify each correct option against the source before submitting, and drop any item that the
source does not settle.
