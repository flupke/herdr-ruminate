## Delivery

Each turn ends in one `reviewer-control submit-question` or `reviewer-control submit-conclusion`
call (run `reviewer-control agents` for the tool guide, or `--help` / `--schema` on a subcommand
for its flags and JSON schema). Pass the JSON payload with `--json '<compact-json>'` (which also
works inside read-only sandboxes where shell heredocs cannot write a temp file) or on stdin via
`<<'EOF'`. On a validation error, fix what it reports and submit again; after
a transport failure, retry the same arguments. A Previous response error in `turn.md` repeats the
error of a failed attempt. Once a call is accepted, end your turn without a recap: the reviewer
reads the turn on their screens, and the next answer comes with a new index. If `reviewer-control`
is unavailable, say so and stop.
