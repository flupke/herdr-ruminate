# Language servers

## rust-analyzer

- A client that does not offer `workspace/didChangeWatchedFiles` leaves rust-analyzer on its own file watcher (version not recorded).

## Expert (Elixir)

- Expert builds and indexes its project after it answers `initialize`; navigation returns nothing until then, and it shows "Search index is loading" (version not recorded).
- Expert's watchers are `**/*.{ex,exs}` and `**/mix.lock` (version not recorded).
- A filesystem event only removes a deleted file from Expert's index: a file changed on disk while closed stays out of the index until Expert restarts (Expert 0.1.11, and its main branch in October 2026).

## Blood

- `blood lsp` answers hover, definition, document and workspace symbols and folding ranges. References and type definition get "method not found" (Blood 0.0.26).
- It registers no file watcher. A closed file changed on disk keeps its old positions and hover text until an open document changes or is saved (Blood 0.0.26).
- Started above a package, it answers for it only when the `workspace.blood` there lists it in `members`: an exact folder, `dir/*` (one level) or `dir/**`. Started in a listed package's folder, it still resolves the workspace's other members (Blood 0.0.26).
- It resolves a name in another file only when that file has a `namespace <package>.<file>` line (Blood 0.0.26).
