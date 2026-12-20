## Sources and citations

`turn.md` names this turn's Unreviewed diffs directory: one diff per file, at the file's own
path, of the changed lines no review mark covers yet. A Displaced diffs line names the index of
the few that are elsewhere. The interview is about these lines; reviewed lines are context. Read
the surrounding code and callers in the repository, and use version control for the full
comparison and the base text.

A citation is `{path, side, lines}` with `notes`: `side` `old` for base lines and `new` for
lines at the review checkpoint, `lines` one-based and inclusive as the diffs number them, or null with a
limitation for non-text content. Citing lines does not mark them. Put missing external context,
unreadable base trees or non-text diffs in `limitations`, never code facts you can check in the
repository.
