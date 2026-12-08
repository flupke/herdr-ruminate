---
name: real-agent-checks
description: Load before running or planning a check with real Claude Code or Codex (the run-ahead and herdr-core contract checks, a real Explore round), after an upgrade of Claude Code, Herdr or herdr-core, or a change to forks, prompt delivery or the fresh agent of a round.
---

# Checks with real agents

The Claude Code checks below are paid: they run real turns on a subscription. Ask the user for
their go before each run, and say what it costs. Run each one once per upgrade or change, not
once per ticket. The rehearsals and unit tests guard the rest of the time.

## The run-ahead contract check

The run-ahead tests play Claude Code with the fake agent. The bodies of
`crates/reviewer/src/runtime/run_ahead/contract.tests.rs` check what the fake agent assumes of
Claude Code, each step naming the assumption it rests on (`Assumption`). Each body runs twice:

- its rehearsal (`rehearse_*`) runs the fake agent, in `make check`, at no cost. It finds the
  faults of the test itself, but not a timing fault that only real Claude Code's pace brings out.
- its contract check (`real_claude_code_*`), ignored by default, runs real Claude Code in a
  private Herdr's pane, at `claude-sonnet-5-5`: about ten turns on the subscription of the
  token's account. A failure names the assumption that broke, and prints the agent's pane.

The contract check has not had a real run yet: its first needs a token from
`claude setup-token`.

Run it after an upgrade of Claude Code or of Herdr, or a change to the fork's command line or
its settings (`claude-fork`'s `arguments.rs`, `pane.rs`, `host.rs`, `settings.rs`,
`stream.rs`), or to the switch and the settling (`claude-fork`'s `switch.rs`,
`review-explore-session`'s `run_ahead/switch.rs` and `run_ahead/settle.rs`).

```sh
claude setup-token   # once: a token of the account whose subscription pays
export CLAUDE_CODE_OAUTH_TOKEN=<the token>
cargo build -p reviewer --bin reviewer-control -p reviewer-fake-agent
cargo nextest run -p reviewer real_claude_code --run-ignored only
```

The agent and its forks log in with that token and run in a configuration of their own under
the test's Herdr directory (`CLAUDE_CONFIG_DIR`, and `XDG_CACHE_HOME`). The check never reads
nor writes `~/.claude` nor `~/.cache`. Never copy the user's credentials there. They take none
of the test's `CLAUDE*` and `ANTHROPIC*` variables but the token. What the check still touches:
the user's `claude` program, run as it is with its updater off, the token's account, and
`~/.local/share/applications/claude-code-url-handler.desktop`, which Claude Code writes when it
is missing.

## The contract check under herdr-core

`crates/reviewer/tests/claude_code_under_hc.rs` checks that real Claude Code takes the
reviewer's prompts through herdr-core as the reviewer expects. It runs the user's `claude` on
the user's login and configuration, with the reviewer's plugin set to this build's
`reviewer-control` by `--settings`: install the plugin first (`make install`). It needs no
token. It leaves in the user's configuration the session of each run, and the trust of its
folder, `~/.cache/herdr-reviewer/hc-contract-check`. It runs their other plugins, hooks and MCP
servers, on a private core. Six Sonnet turns.

Run it after an upgrade of Claude Code or herdr-core, or a change to the prompts' delivery
(`review-thread-service`'s `delivery.rs`, `hc-client`'s `send`, `agent-hooks`'s expectations):

```sh
scripts/dev-shell cargo nextest run -p reviewer --test claude_code_under_hc --run-ignored only
```

It passed with Claude Code 2.1.318 and herdr-core 0.1.18, and with Claude Code 2.1.327 and
herdr-core 0.1.20.

## The Antigravity contract check under herdr-core

`crates/reviewer/tests/antigravity_under_hc.rs` checks that real Antigravity CLI (`agy`) takes
the reviewer's prompts through herdr-core, receives wakeups and replies through
`reviewer-control`, publishes user words on `herdr-bus`, and respects typed text and
cursor-hidden panels (`/help`). It puts this build's `reviewer-control` on `PATH` with no MCP
server registered, runs in a scratch `HOME` (leaving the owner's `~/.gemini/config` untouched)
and authenticates through the owner's system keyring on a private herdr-core. Three low-effort
Gemini turns on the user's Google AI Pro subscription.

```sh
scripts/dev-shell cargo build -p reviewer --bin reviewer-control
scripts/dev-shell cargo nextest run -p reviewer --test antigravity_under_hc --run-ignored only
```

It passed with Antigravity CLI 1.5.18 and herdr-core 0.1.20, and with Antigravity CLI 1.5.20 and
herdr-core 0.1.22, where each `BypassSandbox` command waits for agy's own review of it.

## The Antigravity run-ahead contract check

`crates/reviewer/tests/antigravity_run_ahead.rs` checks the full run-ahead path with real
Antigravity CLI (`agy`) under a private herdr-core: installing the `antigravity-plugin` in a
scratch `HOME`, starting a live TUI session on `gemini-4-carbon` with `--effort low`, forking it
through `agy acp` `session/fork`, guarding `write_file` while allowing a read-only `run_command`
in the fork, discarding an unused fork with `agy conversations clean --yes`, switching the live
TUI to the kept fork with `/resume`, verifying the next live turn remembers parent, fork, and
command output, blocking a joined `/resume` prompt in `PreInvocation` without calling the model,
and resuming back to the parent session. Three low-effort Gemini turns on the user's Google login.

```sh
scripts/dev-shell cargo build -p reviewer --bin reviewer-control
scripts/dev-shell cargo nextest run -p reviewer --test antigravity_run_ahead --run-ignored only
```

It passed with Antigravity CLI 1.5.25 and herdr-core 0.1.20, and with Antigravity CLI 1.5.26.

## Run-ahead with real Claude Code under herdr-app

Checked with herdr-app 0.1.13, herdr-core 0.1.18 and Claude Code 2.1.318, and with Claude Code
2.1.334, where Start's `/clear` opened the conversation of the round's first prompt. Run it again
after a change to the forks, the switch or the fresh agent of a round. About ten Sonnet turns on the user's subscription.
The private herdr-app is in the `visual-testing` skill.

1. `make build`, then herdr-common's `app-sandbox start --plain --size 2400x4000 <name>` (plain:
   Claude Code needs the network; tall, so the pane shows a question's choices), and
   `HERDR_APP_HOME=<its app_home> scripts/herdr-app-mod install`. Run the `herdr-app` and `hc`
   commands below as `app-sandbox herdr-app <name>` and `app-sandbox hc <name>`.
2. Make a scratch jj repository with one change, then `herdr-app do space.new '{"folder": ...}'`.
3. Type the agent into its terminal with `hc send`: `env` with the `CLAUDE*` variables unset and
   `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CONFIG_HOME` and `XDG_CACHE_HOME` unset, then
   `claude --settings <file>`, the file holding `pluginConfigs` with this checkout's
   `bin/reviewer-control` as the plugin's `control`. Accept the folder's trust with
   `hc keys <t> down enter`. The sandbox's terminals have a `HOME` of their own: set `HOME` to
   yours, and `CLAUDE_CONFIG_DIR` to the configuration whose account pays, when it is not
   `~/.claude` (an account at its weekly limit answers no turn). For an agent in Code Mode, add
   `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1`: no fork starts, and the pane says why. When the
   user's settings turn Code Mode on, turn it off with `env` in the `--settings` file. Start the
   reviewer with every folder of herdr-bowtie out of its `PATH`, or a Start calls the user's
   herdr-bowtie. Quit the agent
   with `/exit`.
4. `herdr-app do mod.open '{"name":"herdr-progressive-reviewer"}'`; in the pane, `e`, start the
   round on the Explore page, then press `i` (Continue in the pane). Once `run-ahead.log` in the
   private state says the fork submitted,
   `end`, `1`, `ctrl+enter`: the pane shows the next turn with `Prepared while you were
   thinking`. Reset, to start a round again, takes two clicks within 5 s on the pane's Reset
   corner (`app-sandbox run <name> xdotool mousemove <x> <y> click 1`, at the pixels of `shot`),
   the second on Confirm reset. A new build reaches the round once the pane is closed
   (`pane.close`) and opened again: the round goes on.

## A Start beside a real herdr-bowtie worker

Checked with herdr-bowtie bc668a7c on 2026-12-03. Run it again after a change to the fresh agent
of a round, or to herdr-bowtie's `human-reviews start --replace`. It uses fake agents, never the
user's tasks, and costs nothing.

1. Clone herdr-bowtie and herdr-common side by side in your scratch folder (`jj git clone`), and
   run `scripts/dev-shell make vision` in the herdr-bowtie clone. Drive its
   `scripts/vision-mcp` over stdio from a small script (its private-herdr skill,
   vision-server.md): `start` with `herdr_app` and `herdr_bowtie`.
2. `repo`, then `herdr_bowtie` `project add`. Give the base a `main` from the shell tab with
   `hc send`. `herdr_bowtie` `task new --worker --space <space>`, then `call_tool`
   `declare_ticket` and `wait_on_user` on the worker's terminal, and `fake_agent` `end_turn`.
   Change a file in the task's workspace (`/tmp/focus/repos/<name>.task-1`).
3. Open the reviewer beside the worker: `herdr_app` `do pane.split` with `direction` `right`,
   the worker's `pane` and an `argv` of `bash -c` that goes to the workspace and runs this
   checkout's `target/debug/reviewer --focused-terminal <worker's terminal> --herdr-app-home
   "$HERDR_APP_HOME"`. Put `HERDR_PLUGIN_STATE_DIR`, `HERDR_REVIEWER_PORT` and the clone's
   `target/debug` before `PATH` (quoted: the user's `PATH` has a space). The pane then
   reaches the session's daemon through the sandbox's `XDG_RUNTIME_DIR`; without the clone
   first on `PATH`, it runs the user's installed herdr-bowtie against that daemon.
4. `key` `e`, then start a round from the Explore page (`explore_page`). `fake_agents` lists the
   new agent's `started` with its model,
   and its restart prompt. `fake_agent` `end_turn` on the worker's terminal ends that first
   turn, and the round's first prompt follows. `config settings` with another model for the role
   `human_reviews` shows the next Start's agent on it.

## A Codex TUI in a test

These run a real Codex TUI but call no model API, so they are free and run in `make test`:
`crates/reviewer/tests/codex_daemon.rs`, `crates/reviewer/tests/codex_hooks.rs` and the
run-ahead tests of `crates/reviewer/src/runtime/run_ahead/codex.tests.rs`. Each runs the TUI in a
private Herdr server, on an unmanaged app server and a scratch home, with a local model fixture
(`review_test_support::codex`). They need `codex` on the `PATH`. Codex needs no contract check:
these tests run the real program.
