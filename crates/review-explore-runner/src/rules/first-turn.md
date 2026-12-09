# First turn

1. Read the change description in `round.md`, any ticket or spec it names that you can read,
   the repository's glossary (such as CONTEXT.md or GLOSSARY.md) if it has one, every
   Unreviewed diff in `turn.md`, and the surrounding source and callers. If this agent session
   wrote the change, verify every fact about the code in the description, the diffs and the
   source rather than from memory, while keeping the ticket and any decisions the reviewer
   already stated.
2. Write the design explanation (see Design in `index.md`).
3. Build the agenda (`topics`): one topic for each place where the spec does not make sense,
   and one for each open design or code decision or reachable risk, omitting what a clear spec
   that makes sense already decides (see Questions in `index.md`). Rank topics that others
   build on first.
4. Write the first question (see Questions in `index.md`) on the decision the rest of the
   change builds on, or on its largest or riskiest area.
5. List in `not_relevant` the diff rows you read that hold no decision (see Not relevant in
   `index.md`).
6. Run `reviewer-control submit-question` with the identity, `design`, `topics` and `next`
   (plus `glossary` when needed). A change that raises no question gets
   `reviewer-control submit-conclusion` instead (see `conclusion.md`), its `summary` carrying
   the design explanation.
