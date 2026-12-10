---
name: install-check
description: Load before changing or testing `make install` or `make uninstall` (scripts/install-here, scripts/install-machines, reviewer-control mcp-cleanup, codex-plugin, scripts/herdr-app-mod), or resolving a reviewer port conflict.
---

# Testing `make install`

A change to `make install` (the `Makefile`'s `install` target, `scripts/install-here`,
`reviewer-control mcp-cleanup`, `codex-plugin`, `scripts/herdr-app-mod`) is tested by running it
in a scratch home. Never run it in the user's home: it would change their Claude Code, Codex and
herdr-app.

A scratch home does not keep `make install` off the user's other machines: `hc` still reaches
them, and `scripts/install-machines` installs there. Pass `MACHINES=none` in a scratch home.

## In a scratch home

Every home the install writes follows `HOME` once `CODEX_HOME`, `CLAUDE_CONFIG_DIR`,
`HERDR_APP_HOME`, `XDG_DATA_HOME` and `XDG_CONFIG_HOME` are unset.

- Keep `CARGO_HOME` and `RUSTUP_HOME` on the real home, or the release build fetches every
  crate again.
- Set `HOME` inside the dev shell, so Nix still finds its own.
- Make `S` an absolute path, since it becomes `HOME`.
- The mods install only into an existing herdr-app home, and the keys only into an existing
  `keys.json`: create them first.

```sh
S=<scratch>; mkdir -p "$S/home/.config/herdr-app" && echo '{"global":{}}' > "$S/home/.config/herdr-app/keys.json"
scripts/dev-shell bash -c '
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$1/home"; unset CODEX_HOME CLAUDE_CONFIG_DIR HERDR_APP_HOME XDG_DATA_HOME XDG_CONFIG_HOME
make install MACHINES=none' _ "$S"
```

It still writes the checkout's `bin/` (the binaries, and `bin/codex-plugin` with Codex).

Run it from a jj workspace, never from the checkout the user installed: the install writes that
checkout's `bin/`, and restarts the user's open review panes.

## Without Codex

To stand for a machine without Codex, such as rayon-scout, drop from `PATH` each directory
that holds a `codex`. Put this before `make install` in the command above:

```sh
OLD_PATH=$PATH; PATH="$(printf '%s\n' "$PATH" | tr : "\n" | while read -r d; do [ -x "$d/codex" ] || printf "%s:" "$d"; done)"; export PATH="${PATH%:}"
```

The `\n` after `$PATH` keeps its last directory: `read` drops a line with no newline. A
directory dropped for its `codex` takes its other programs with it, such as an npm global `bin`
or `~/.local/bin` that holds `claude` too, and then `make install` skips Claude Code's plugin, with
a note. So, after the filter and before `make install`, inside the same command, put links
to the programs it lost first on `PATH` (`$1` is the scratch folder there):

```sh
mkdir -p "$1/links"
for p in claude make jq; do command -v "$p" >/dev/null || ln -sf "$(PATH=$OLD_PATH command -v "$p")" "$1/links/$p"; done
export PATH="$1/links:$PATH"
```

A run after a partial install is safe: what is already registered says so.

`make install` then ends with exit 0, and says it skipped Codex's plugin. The scratch home holds:

- the link `.local/bin/reviewer-control`;
- the link `.local/share/herdr-progressive-reviewer/reviewer`;
- the Claude Code plugin (`.claude/plugins`);
- the Antigravity CLI plugin (`.gemini/config/plugins/herdr-progressive-reviewer`), when `agy` is on `PATH`;
- the two mods and their keys in `.config/herdr-app`;
- no `herdr_reviewer` MCP registration in `.claude.json`, `.codex/config.toml`, or
  `.gemini/config/mcp_config.json` (any pre-existing `herdr_reviewer` entry is removed without
  creating missing files);
- in `.gemini/antigravity-cli/settings.json`, when it granted the old `herdr_reviewer` MCP tools
  (`mcp(herdr_reviewer/...)`), one grant per agent command of `reviewer-control` in their place,
  such as `command(reviewer-control reply)`;
- no `.codex`.

The install ends with `reviewer-control restart-reviewers`, which asks each open reviewer of
the user that runs the checkout's own `bin/reviewer` to restart: a scratch home does not keep it
from the user's panes, only a checkout that the user's panes do not run, such as a jj workspace.
An install from a workspace finds none, and prints nothing. To see a restart, start a vision
session, whose reviewer runs `target/debug/reviewer`, replace that file as `make build` does
(`cp` to `reviewer.new`, then `mv -f` over it), and run `target/debug/reviewer-control
restart-reviewers`: the pane shows "Restarted onto the newly installed reviewer" with its
drafts, under the same process ID. During an Explore turn, the pane first says it restarts once
the turn ends.

The install writes no `bin/codex-plugin`. One that an earlier install with Codex wrote stays
until `make uninstall`.

## On the other machines

`scripts/install-machines` (the end of `make install`, and `make install-machines`) sends the
build to the user's real machines: run it only to install there, as the post-merge install does.
It runs every machine at once, then prints each one's lines under its name. On each machine,
check what the review pane's mod finds, as `LINKED_REVIEWER` in `herdr-app-mod/common.js` does:
`hc exec --on <machine> -- sh -c '<LINKED_REVIEWER>'` prints the reviewer under
`~/.local/share/herdr-progressive-reviewer/build`. On a machine with herdr-app, `hc exec --on
<machine> -- herdr-app check <mod folder>` loads each mod once, and says `check passed`.

## Client-only mods (no local Rust build)

`make install-mods` (or `scripts/herdr-app-mod install` without `bin/reviewer`) and
`reviewer-control herdr-app-mod script | bash` install only the two herdr-app mods with
`REVIEWER = null` so a client computer can open review panes and Explore pages on other machines
without a local Rust build. Test them in a scratch `HERDR_APP_HOME`, never the user's home.

## Uninstall

`make uninstall` also runs `herdr plugin unlink` when `herdr` is on `PATH`, which may reach the
user's Herdr. In the scratch home, run its steps one by one, such as
`bin/reviewer-control codex-plugin uninstall`, or drop `herdr` from `PATH` too. Without
`codex`, `codex-plugin uninstall` removes `bin/codex-plugin` and leaves Codex's home as it is.
`bin/reviewer-control mcp-cleanup --uninstall` removes from
`.gemini/antigravity-cli/settings.json` both the old `mcp(herdr_reviewer/...)` grants and the
`command(reviewer-control ...)` grants, and adds none.

## A port conflict

One agent and one reviewer are supported per repository. For a port conflict, set
`HERDR_REVIEWER_PORT` to the same nonzero port in the reviewer's and the agent's environment,
or pass `--port <port>` to `reviewer-control`. A busy port is reported; the reviewer never
switches address silently.
