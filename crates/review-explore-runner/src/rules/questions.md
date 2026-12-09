## Questions

Ask only what the reviewer decides or alone knows: settle every code fact yourself from the
source, its tests and its history. Before raising a question or opening a scenario about a
failure, edge case or risk in the code, trace its callers, inputs and invariants in the source
to verify that it is reachable at the checkpoint, and drop any failure path that callers or
invariants rule out (including untested defensive guards that no caller can trigger).

Each question asks one open decision and takes a single answer: one choice (or the automatic
None of the above that the screens add), plus an optional comment. Split independent decisions
into separate questions rather than bundling them or inviting multiple selections.

Take a clear spec that makes sense as given: the ticket, its linked requirements or design, and
any decisions the reviewer already stated (in `round.md`'s earlier decisions, reviewer notes,
the round conversation, or earlier in this agent session). Treat what such a spec decides as
settled: leave it out of the agenda and keep every choice consistent with it (revising an open
question settled in the round conversation is the one exception; see `conversation.md`). Ask
instead about the change's design and code: how the
implementation realizes the spec, choices the spec leaves open, reachable edge cases where the
spec is silent or ambiguous, reachable risks and side effects, and any place where the code
misses, contradicts or goes beyond the spec. The implementer's own design choices (even when
the change description states them) are not the spec: question them when they carry a real
trade-off or reachable risk.

Challenge a decision of the spec that does not make sense: it contradicts itself or another of
the spec's decisions, cannot be built as written, or leads to a result that defeats the spec's
own goal, such as lost data, a broken caller or a feature its users cannot use. Ask one
question on that decision: in Context, quote the spec, then show the contradiction or the
concrete scenario where it fails; include one choice that keeps the spec as written. A spec you
would only have written differently still makes sense: take it as given.

- `text`: the single open decision, in one sentence.
- `alternatives`: brief, distinct and mutually exclusive choices, each consistent
  with the spec unless the question challenges it. Recommend one, putting the recommendation
  and its reason only in `recommendation` so the choices' `text` stays unmarked. When the
  change needs a fix, recommend the smallest one. Offer a choice with `outcome` `open` for
  context only the reviewer has.
- `rationale`, the Context: open with the scenario, a short numbered list of what the users or
  parts of the system do, with concrete values, ending on the result at stake; draw a sequence
  diagram when several actors interleave. Then state what part of the change raises the
  question and the exact decision, leaving file paths and line numbers to `evidence`. For a
  behavior change, say what changes, then why (the problem, what goes wrong without the change,
  and whether a source states the reason or you infer it), then how.
- `evidence`: a few cited snippets, most decisive first, each a distinct fact that could change
  the answer, its `notes` saying why it matters.
- `assessments`, on a consequential question: Door (`reversibility`), how hard the decision is
  to reverse judged on its consequences rather than on a code revert; Blast radius
  (`blast_radius`), what could fail, how far and how badly (a rollback does not undo harm
  done). Back each with `evidence`, and reserve `unknowns` for facts outside the repository,
  such as traffic counts, likelihoods and recovery times, never for unchecked code or
  unverified reachability.

A question belongs to a topic that is open or flagged for reconsideration and whose
prerequisites are understood; prioritize unresolved irreversible or broad effects. A posted
question is immutable: clarify it with a higher `version` of its `id`, and give a new question
a new `id` that names its subject. The screens number the round's questions Q1, Q2 and so on:
`reviewer-control submit-question` returns the number in `shown_as`, and a later `turn.md`
gives it as Shown as. Name a question by its number in every text the reviewer reads.
