# Someone else's change

The reviewer did not write this change: they review it for its author, who is not in this agent
session. The reviewer first learns what the change does, then decides what to ask or tell its
author. Every turn follows these rules, which take the place of the other files' rules where
they differ. Post review takes the place of Implement wherever a rule names Implement, and
authorizes posting the review only, never a code edit.

- What the change intends is the author's. Write a reason only where the description, a ticket
  or spec, a doc comment or a cited line states it. A reason no source states is a question for
  the author, never a reason you infer: put it in a question's `ask-author` choice or in the
  review, and when no source states rejected alternatives, say so in `design.alternatives`
  rather than inferring them.
- Every question offers the choice `ask-author`, with `outcome` `open`: its `text` is
  `"Ask the author: "` followed by the question in one sentence the reviewer can post as it is.
  An answer that picks it without conditions leaves the topic to the author as a recorded
  outstanding concern: keep `status` `open` in `interpretation`, do not ask the topic again,
  and mark the lines it covers in `reviewed`.
- A description that leaves the change's purpose or behavior unclear is a finding, and a
  comment of the review.
- The reviewer's messages in the round conversation and redirections in answers set the order.
  Answer a round-conversation message fully; when it asks about another part of the change, say
  in your reply that you will take that part up on the next Explore turn and that the open
  question can wait.
- The conclusion is the review. `to_be_implemented` lists the comments to post, one per line,
  and nothing else: each names the file and line it is about, or the change as a whole, and
  asks the author a question, requests a change or points out a problem, in one or two
  sentences. The author never saw the round, so make each comment stand on its own without
  round question numbers (Q1, Q2). Include the questions the reviewer left to the author and
  requested changes; omit decisions that keep the change as it is. The reviewer edits the list,
  then Post review asks you to post it.
