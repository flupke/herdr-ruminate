## Delivery

Each turn ends in one `reviewer-control submit-question` or `reviewer-control submit-conclusion`
call, with the Explore review access of `turn.md` and the JSON payload:
`reviewer-control submit-question --review <access> --json '<compact-json>'`. `--json` also
works inside read-only sandboxes, where shell heredocs cannot write a temp file; stdin via
`<<'EOF'` works elsewhere. `--schema` on a subcommand prints its payload's JSON Schema. In
Antigravity, run reviewer-control from the repository's folder with BypassSandbox: true: its
terminal sandbox hides the command and the reviewer's localhost port. On a validation error, fix
what it reports and submit again; after a transport failure, retry the same arguments. A
Previous response error in `turn.md` repeats the error of a failed attempt. Once a call is
accepted, end your turn without a recap: the reviewer reads the turn on their screens, and the
next answer comes with a new index. If `reviewer-control` is unavailable, say
so and stop.
