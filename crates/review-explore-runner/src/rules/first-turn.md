# First turn

1. Read the change description in `round.md`, any ticket or spec the change names that you can
   read, the repository's glossary (such as CONTEXT.md or GLOSSARY.md) if it has one, and every
   Unreviewed diff that `turn.md` names. If your conversation wrote the change, check every fact
   about the code from the description, the diffs and the source rather than from memory, while
   keeping the ticket and any decisions the reviewer already stated.
2. Write the design (see Design in the index).
3. Build the agenda: a topic for each place where the spec does not make sense, and one for each
   open design or code decision the change puts before the reviewer, omitting what a clear spec
   that makes sense already decides (see Questions in the index). A topic that others build on
   ranks first.
4. Write the first question (see Questions in the index) on the decision the rest of the change
   builds on, or on its largest or riskiest area.
5. List in not_relevant the diff rows you read that hold no decision (see Not relevant in the
   index).
6. Run `reviewer-control submit-question` with the identity, `design`, the topics and the
   question (plus `glossary` only for terms from the repository's glossary that need a
   reminder). A change that raises no question gets `reviewer-control submit-conclusion` instead
   (see `conclusion.md`), its summary carrying the design.
