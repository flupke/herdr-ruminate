<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/logo-horizontal-dark.svg">
    <img alt="Progressive reviewer" src="docs/logo/logo-horizontal-light.svg" height="64">
  </picture>
</h1>

**Review the code your agent writes, without reading it twice.**

A code review pane for herdr-app, beside your coding agent.
Works with Git and jj, Claude Code and Codex.

## Progressive reviews

Mark files or hunks as reviewed. When the agent changes the code, only what changed since your
review comes back.

<img alt="The review pane: reviewed files checked, a diff that folds the reviewed hunks and shows the line changed since review, and the agent's reply in a review thread" src="docs/screenshots/pane-review.webp">

In a jj repository, review several commits as one diff: press `v` `v`, drag over the commits, or
press `space` on the first and the last, then `enter`. Each commit keeps its own marks, so what you
read in the group is read in each commit. The group closes when the working copy moves to another
commit. `reviewer-control review-commits '<revset>'` picks the commits from a command line.

## Threads with your agent

Comment on any line, and your agent answers in the thread.

<img alt="The Threads tab: the review threads and their conversation with the agent" src="docs/screenshots/pane-threads.webp">

## Explore

The agent explains the change and asks you the decisions that matter, in your browser or on
your phone. Start runs each round in the agent beside the pane. An agent that herdr-bowtie
started keeps its session, through the round and the implementation after it; Claude Code that
you opened yourself starts a new conversation.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/explore-question-dark.webp">
  <img alt="An Explore question on the Explore page, with its choices and the agent's recommendation" src="docs/screenshots/explore-question-light.webp">
</picture>

### Run-ahead

While a question waits for you, run-ahead prepares the agent's next turn in the background:
it forks the agent's session for each choice of the question, and each fork takes the turn
that would follow. When you pick a prepared choice, with no comment, the agent continues as that fork,
and the next question shows at once. A fork still working is waited for; Stop waiting hands
your answer to the agent.

Run-ahead is always on. It needs Linux, Claude Code, and the reviewer's Claude Code plugin
that `make install` installs: restart an agent started before the install. Without them, the
pane's Explore tab says why it is not available.

Each fork costs about one agent turn, mostly read from the prompt cache. Your answer goes to
the agent as usual, and the forks are discarded, when you add a comment, choose None of the
above, send the agent back to the drawing board or write in the round conversation, or when
the agent or the review changed since the forks started. A line under the turn says why.
After three failures of its own in a row, run-ahead stops for the round.

`bin/reviewer-control stats` says whether it pays: the share of answers that used a prepared
turn, why the others did not, your wait after an answer with and without one, and the tokens
the forks spent.

## Install

On Linux or macOS, install herdr-app, Rust, a C compiler, Make, Git, jq, and Claude Code's
`claude` command, which `make install` runs. For jj repositories, use jj 0.43.0 or later.
Codex is optional: without `codex` on your `PATH`, `make install` skips the reviewer's Codex
plugin, and says so.

```sh
git clone https://github.com/flupke/herdr-progressive-reviewer.git
cd herdr-progressive-reviewer
make install
```

Keep the checkout in place, and restart your agent to load the reviewer's hooks plugin. The install
links `reviewer-control` into `~/.local/bin`, removes any legacy `herdr_reviewer` MCP entries
(Antigravity's grants of the old tools become grants of `reviewer-control`'s commands), adds
the reviewer's mods to herdr-app, and binds `ctrl-b d`, which opens the review pane, and `ctrl-b
o`, which opens its Explore page, in `~/.config/herdr-app/keys.json`;
`make install REVIEW_KEY=<key> REVIEW_PAGE_KEY=<key>` binds others. herdr-app then takes that
file as yours, and stops adding its new default shortcuts to it.

The install then restarts each open review pane onto the new build, in the same pane: the
reviewer stops as when its pane closes, and starts again with what it saved, drafts included.
A pane in the middle of an Explore turn restarts once the agent has answered.
A review pane opened before the install of this feature runs on until you reopen it, and the
install names its process.

The review pane of an agent runs on the agent's machine, beside its repository, and shows in
your window. So `make install` also installs its build on every other machine that `hc machine ls`
lists, each with what it needs:

- a machine that runs agents, with `claude`, `codex` or `agy` on its `PATH`, takes the reviewer,
  its agents' plugins and, with a herdr-app home, the mods, in
  `~/.local/share/herdr-progressive-reviewer/build`;
- a machine that runs only herdr-app, such as a laptop that views agents on other machines,
  takes the mods;
- a machine with neither takes nothing.

The machines need no checkout and no Rust: with the Nix dev shell (`scripts/dev-shell make
install`), the build links against glibc 2.28 and runs on any Linux of the same architecture.
A machine that is not connected is skipped, and says so: `make install-machines
MACHINES=<machine>` installs on it once it is back. `MACHINES=none` installs on this machine
only, and `MACHINES="<machine> <machine>"` on those machines only. `make uninstall` uninstalls
on this machine only.

On a client computer that cannot be reached from where you install, install the herdr-app mods
straight from any machine where the reviewer is installed:

```sh
hc exec --on <machine> -- sh -c '$HOME/.local/bin/reviewer-control herdr-app-mod script' | bash
```

(or `make install-mods` / `scripts/herdr-app-mod install` in a checkout without building). To
remove those client-only mods later, pipe the same command to `bash -s uninstall`.

On another machine, the review pane does not follow
your window's focus: it stays on the agent it opened beside, unless a herdr-app runs on that
machine too, whose focus it then follows. The Explore page is served only on the reviewer
machine's Tailscale IPv4 address (starting at First port, 8790 by default): press `ctrl-b o`
in its tab to open that Tailscale URL directly in your browser, or use the URL or QR code in
the Explore tab from any computer or phone on Tailscale.

The page is served over HTTPS at the machine's Tailscale name, such as
`https://<machine>.<tailnet>.ts.net:8790`, with a certificate from `tailscale cert`, so the
browser can show its desktop notifications. This needs MagicDNS and HTTPS certificates turned on
for the tailnet (the DNS page of the Tailscale admin console), and, on Linux, the reviewer's user
as Tailscale's operator: run `sudo tailscale set --operator=$USER` once. Without them, the page
is served over plain HTTP at the Tailscale address, and the Explore tab says why, with a Retry.
A reviewer restarted in place, by `make install` or `reviewer-control restart-reviewers`, keeps
its page's port and token, so an open Explore page reconnects by itself.

## Get started

Focus your agent's terminal in the repository and press `ctrl-b d`: the review pane opens
beside it, and the same key closes it. Press `?` for every shortcut.

The pane's theme is `theme = "<name>"` in `~/.config/herdr-progressive-reviewer/config.toml`:
`catppuccin` (the default), `catppuccin-latte`, `catppuccin-frappe`, `catppuccin-macchiato`,
`dracula`, `nord`, `gruvbox`, `gruvbox-light`, `one-dark`, `one-light`, `solarized`,
`solarized-light`, `github-light` or `monokai`.

Jev, which marks changed lines too insignificant to review, runs with a TypeSafe API key:
`TYPESAFE_API_KEY` in the review pane's environment (under herdr-app, the one your agent
started with), or `typesafe_api_key = "<key>"` in that `config.toml`; keep the file readable by you alone (`chmod 600`). The environment's key wins.

The pane's header and the Explore page link to the Linear issues the reviewed change names, in
its description, its bookmarks or its jj workspace's name, such as `(ENG-12)` or
`eng-12-fix-login`, once that `config.toml` names your Linear workspace, as in its addresses,
and the keys of its teams:

```toml
[linear]
workspace = "acme"
teams = ["ENG", "OPS"]
```

The Explore page's past rounds are named by the pull request of the change they reviewed, or
its ticket, with their numbers as links, when the reviewer finds them as a round starts: the
pull request whose branch is one of the change's bookmarks or jj workspaces, through `gh`, on
the GitHub repository of the jj repository's `upstream` remote, else its `origin`, else the
first on GitHub; the GitHub issues that the description or the pull request's body names
(`Fixes #12`, an issue's link) or a `t12-slug` bookmark or workspace names; and the Linear
issues of the teams above, or linked to. Without `gh`, logged out or offline, the tickets keep their links, and a
round keeps its description's first line as its name.

Contributor instructions are in [AGENTS.md](AGENTS.md).
