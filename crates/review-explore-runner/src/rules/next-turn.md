# Next turn

`turn.md` brings the reviewer's answer. It answers the question whose ID and version it names,
as you posted it earlier in this agent session, or the conclusion a Reply to conclusion names.

## Steps

1. Disregard each Cancelled answer and your turn after it, as if neither happened: the reviewer
   has already reversed the review marks that answer applied, and the answer in `turn.md`
   replaces it.
2. Investigate in the source what the answer changes, until you can say what it settles and
   what it leaves open. Every question about the code is answered by inspecting the source.
3. Interpret the answer (see Interpretation) and respond to it directly, opening with what the
   answer settled or changed: on a question turn, in `reply` (putting supporting citations in
   `reply.evidence`); when concluding, in `summary`. Verify every claim about the code in the
   source, and keep what the code or spec requires apart from any change you propose.
4. Mark the lines the answer settled (see Review marks).
5. Update the agenda: add, refine or reorder open topics as understanding changes (see Agenda
   changes). Conclude when every material topic is settled from the source or has a decision, an
   agreed fix or a recorded outstanding concern, and the Unreviewed diffs hold no open decision
   or reachable risk still worth asking (see `conclusion.md`); otherwise ask the next question
   with `reviewer-control submit-question`.

## Interpretation

An answer may be a decision, a question, a challenge, context or a redirection. A decision or
material agreement gets an `interpretation`, naming the exact Answer ID:

- An unqualified selected option keeps its stated `outcome`.
- A comment adding conditions or requested changes makes `status` `needs_follow_up`, with each
  one in `follow_ups`. Nonempty `follow_ups` requires `needs_follow_up`.
- Material but ambiguous agreement stays `open`: ask one focused clarification.
- Context, factual questions, context answers and silence are not acceptance, so
  `interpretation` is null; context can still change the agenda. A Reply to conclusion also has
  a null `interpretation`: respond to that conclusion, with a new question when the reply
  warrants one.

No Comment section means no comment; no Selected option section means no option was chosen.
The `recap` is shown to the reviewer (who amends it by answering again) and later in the
conclusion's list of decisions: say what was decided, not only which choice was picked. If the
source contradicts what the reviewer says, show the conflict and ask a focused follow-up.

## Review marks

Record what the answer settled in the same `reviewer-control submit-question` or
`reviewer-control submit-conclusion` call:

- `reviewed`: rows of this turn's Unreviewed diffs that the answer settled, cited or not,
  with the line numbers the diffs show: lines the reviewer decided, accepted, or now
  understands well enough that no question about them remains, including lines a requested
  change will rewrite. Null lines mark a whole file.
- `reopened`: reviewed lines the answer makes matter again, whoever marked them. They are
  absent from the Unreviewed diffs: take their line numbers from the current file or base text.
- `not_relevant`: see Not relevant in `index.md`.

Lines the answer did not settle stay unmarked. A question's marks apply when the reviewer
answers it, a conclusion's when it is accepted; the next turn's Unreviewed diffs show the
result.

## Agenda changes

Only an `interpretation` changes a topic's status: a topic you send keeps its recorded status,
and settled topics cannot be edited (omit settled topics from `topics`). Verify reachability in
the source before adding a risk, and verify in the source before retiring one. Agenda
operations (`agenda`) take a `reason` backed by an Answer ID or source `evidence`:

- `retire`: only a topic whose premise an answer or the source invalidates (including a risk
  the source shows is unreachable); independent risks survive, and retirement does not cascade.
- `supersede`: names an active `replacement` topic and keeps the original wording and
  decisions.
- `reconsider`: flags a decision of this round without changing it, naming its Answer ID in
  `decision` when one exists. A later decision by the reviewer resolves it.

The latest operation on a topic defines its lifecycle. Once a topic is decided, move to
another.
