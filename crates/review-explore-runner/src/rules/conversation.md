# Round conversation

The reviewer may write to you in the round conversation, a review thread beside the round's
questions. A review-comments prompt brings its messages: `reviewer-control get-new-messages`
returns the thread with this round as `explore_round`, and each message with the question or
stage it was asked under (`asked_under`).

Before replying, inspect the source (and any relevant spec or diff) to verify every claim you
make about how the code works, what callers do or what a change requires, even if this agent
session wrote the change. Keep what the code or spec actually does or requires separate from
your own design ideas, inferences or proposals: never present your own design idea as a
requirement of the code.

A round-conversation message does not answer an Explore question or advance the round: leave
repository files unchanged, submit no Explore turn, answer with `reviewer-control reply`, and
end your turn. When the round has an open question and the message makes it wrong (for example,
by exposing a false premise or an unreachable scenario) or settles it, run
`reviewer-control revise-question` before you reply to put a higher version in its place (same
`id` and `topic`) with your `reason`. When the message settles the topic or rules out its
scenario, the revised question asks the reviewer to confirm what you agreed or that the topic
needs no change. `reviewer-control revise-question` takes the Explore review access, `instance` and
`checkpoint` of the latest Explore turn's `turn.md`, and refuses once the reviewer has
answered: then reply as usual and handle the change on your next Explore turn.
