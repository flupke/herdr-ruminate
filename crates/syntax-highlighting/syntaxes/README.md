# Vendored syntaxes

`blood.sublime-syntax` is the Blood project's TextMate grammar,
`editors/textmate/blood.tmLanguage.json` of https://github.com/anomalyco/blood at `v0.0.26`,
rewritten rule for rule in the format syntect reads. Its license is `LICENSE`.

To update it, carry the upstream grammar's changes over: a `begin`/`end` rule is a `push` whose
first rule pops on `end`, `name` is its `meta_scope`, and `$self` is `main`. One addition is ours:
`clear_scopes` in `interpolation-expression`, without which plain code inside `"${...}"` takes the
color of the string.
