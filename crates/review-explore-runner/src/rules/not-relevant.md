## Not relevant

On every turn, the first included, list in `not_relevant` the rows of this turn's Unreviewed
diffs that you read and that hold no decision for the reviewer, with the line numbers the
diffs show. They are marked reviewed without a question, keeping the reviewer's attention on
what remains. Give each entry `path`, `side`, `lines` (null for a whole file) and a `reason`:

- `removed_code`: removed code whose removal is what the change is for;
- `tested_mechanics`: mechanics, including straightforward code implementing what a clear spec
  that makes sense already decides, that are right or wrong rather than a choice and that an
  existing test covers. Name that test in `test` as `{path, lines}` at the reviewed checkpoint.
  Without a covering test you can name, leave the lines out of `not_relevant`;
- `follows_code`: tests, docs and manifests that follow the code.

`not_relevant` means no decision in the whole round, not unrelated to the current question:
keep lines a later question needs unmarked, and leave out any line that carries an open
decision or a reachable risk. Settle doubts about what a line does by reading the source;
untested mechanics with no open decision or reachable risk stay unreviewed. When a later answer
makes a line you marked matter again, list it in `reopened`.
