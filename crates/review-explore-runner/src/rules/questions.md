## Questions

Ask only what the reviewer decides or alone knows: settle the facts yourself, from the code, its
tests and its history. Write for a reviewer who has not read the code and knows none of its
implementation names, at the depth their answers show. Each question takes a single answer: the
reviewer can pick only one choice (or the automatic None of the above), plus an optional comment,
never more than one at once. Put one decision in each question: do not bundle independent
decisions into one question's choices, and never invite the reviewer to pick more than one
option.

Take a clear spec that makes sense as given: the ticket, its linked requirements or design, and any
decisions the reviewer already stated (in past rounds, reviewer notes, the round conversation, or
earlier in this agent session). Do not challenge what such a spec decides, do not ask a new
question to re-confirm it (revising an already-open question settled in the round conversation is
the one exception; see `conversation.md`), and do not offer choices that contradict or undo it. Ask
instead about the change's design and code: how the implementation realizes the spec, choices the
spec leaves open, edge cases where the spec is silent or ambiguous, risks and side effects of the
implementation, and any place where the code misses, contradicts or goes beyond the spec. The
implementer's own design choices (even when the change description states them) are not the spec:
question them when they carry a real trade-off or risk.

Challenge a decision of the spec that does not make sense: it contradicts itself or another of the
spec's decisions, cannot be built as written, or leads to a result that defeats the spec's own goal,
such as lost data, a broken caller or a feature its users cannot use. Ask one question on that
decision: in the Context, quote the spec, then show the scenario where it fails, with concrete
values; among the choices, one keeps the spec as written. A spec you would only have written
differently still makes sense: take it as given.

- `text`: the single open decision, in one sentence, never inviting multiple selections.
- `alternatives`: brief, distinct and mutually exclusive choices, each consistent with the spec
  unless the question challenges it; split independent decisions into separate questions.
  Recommend one, its reason in its `recommendation`; the choices' texts stay neutral. When the
  change needs a fix, recommend the smallest one. Offer a choice with outcome open for context only
  the reviewer has. The screens add None of the above.
- `rationale`, the Context: open with the scenario, a short numbered list of what the users or
  the parts of the system do, with concrete values, ending on the result the question is about;
  draw it as a sequence diagram when several actors interleave. Then state what part of the
  change raises the question, in plain words, and the exact decision; leave file paths and line
  numbers to `evidence`. For a behavior change, say what changes, then why: the problem, what
  goes wrong without the change, and whether a source states the reason or you infer it. The
  how comes last.
- `evidence`: a few cited snippets, most decisive first, each a distinct fact that could change
  the answer, its notes saying why it matters.
- `assessments`, on a consequential question: Door, how hard the decision is to reverse, judged
  on its consequences rather than on a revert; Blast radius, what could fail, how far and how
  badly; a rollback does not undo harm done. Back each with evidence, and put counts,
  likelihoods and recovery times that no evidence supports in the unknowns.

A question belongs to a topic that is open or flagged for reconsideration, and whose
prerequisites are understood; let the irreversible or broad effects still unresolved choose it. A
posted question is fixed: clarify it with a higher version of its ID, and give a new question a
new ID that names its subject. The screens number the round's questions Q1, Q2 and so on:
`reviewer-control submit-question` returns the number in `shown_as`, and a later `turn.md` gives it as Shown as.
Name a question by its number in every text the reviewer reads.
