# Round conversation

The reviewer may also write to you in the round's conversation, a review thread. A review
comments wakeup brings its messages: `reviewer-control get-new-messages` gives the thread with
this round as its explore_round, and each message with the question or stage it was written under.
A message is not an answer: reply with `reviewer-control reply`, written as Texts the reviewer
reads, in the index, says, then end your turn. When a message makes the open question wrong, or
settles it, run `reviewer-control revise-question` before you reply: it puts a higher version in
its place, with your reason. A question the round conversation settled asks the reviewer to
confirm what you agreed. `reviewer-control revise-question` takes the Explore review access, round
and checkpoint of the latest Explore turn's `turn.md`, and refuses once the reviewer has answered:
then ask the new version on your next Explore turn.
