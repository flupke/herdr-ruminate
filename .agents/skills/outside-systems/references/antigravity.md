# Antigravity CLI (`agy`)

What Antigravity CLI (`agy`) was seen to do, with the version seen on.

## CLI and environment

- The CLI binary is `agy`, with `--print` (`-p`) for a single non-interactive prompt, `--prompt-interactive` (`-i`) for an initial interactive prompt, `--resume` (`-r`, `--conversation`) and `--continue` (`-c`) to resume a conversation, `--model`, `--effort` (`low|medium|high|xhigh|max`), `--mode` (`accept-edits|auto|plan`), `--add-dir` and `--settings` (1.5.18).
- `agy` runs on the user's Google account stored in the system keyring (e.g. `GNOME_KEYRING_CONTROL`), so a child `agy` started with a scratch `HOME` can still authenticate and run turns without touching the user's `~/.gemini` (1.5.18).
- Under a parent `agy` session, unset inherited `ANTIGRAVITY_*` variables when starting an isolated child `agy` (1.5.18).
- Global CLI settings live in `~/.gemini/antigravity-cli/settings.json`; exit the TUI with `/exit`, `/quit` or `Ctrl+D Ctrl+D` (1.5.18).

## Status reporting and hosts

- Under herdr-core (`hc`), `agy` reports its state with OSC 7501 as `app=antigravity` (`state=idle`, `state=working`, `state=done`, `state=blocked:kind=permission:app=antigravity:msg=...`), terminated by `ESC \` (1.5.18, hc 0.1.20).
- On an untrusted folder, `agy` opens a folder-trust dialog ("Accessing workspace ... > Yes, I trust this folder") and reports `state=blocked:kind=permission` until Enter accepts it (1.5.18, hc 0.1.20).
- In a fresh `HOME`, interactive `agy` shows a first-run "Terms of Service & Data Use" dialog reporting `state=blocked`, where `Down`, `Right`, `Enter` moves focus from the opt-in checkbox to `[Done]` (1.5.18, hc 0.1.20).
- In `auto` mode, `agy` asks for permission (`Allow calling this tool?`) and reports `state=blocked` before calling an MCP tool unless the user chooses to persist approval to `settings.json` (1.5.18, hc 0.1.20).
- `hc` `terminal.send` types a prompt into `agy`'s input box and submits it; `agy` transitions to `state=working` within herdr-core's window (`started: true`) and reports `state=done` with `turn` incremented once the turn finishes (1.5.18, hc 0.1.20).
- Herdr 0.9.5 has no built-in agent-detection manifest for `agy` (0.9.5).

## Terminal sandbox

- In the default `auto` mode, `agy` runs `run_command` in its terminal sandbox even without `--sandbox`, with a fresh `settings.json` (1.5.20).
- The sandbox mounts `/`, `/usr` and `/etc` read-only and, of the home folder, only `agy`'s own binaries, its state and the workspace: `~/.local/bin` is hidden, so a CLI linked there fails with `command not found` (1.5.20).
- The sandbox has its own network namespace: a connection to `127.0.0.1` is refused while a server listens there on the host (1.5.20).
- A model told nothing retries a failed command with `BypassSandbox: true`, which `auto` mode then refuses ("running outside the sandbox is blocked by policy"), interactive or `--print`; told in the prompt to run a command with `BypassSandbox: true`, it does so from the first call, and `agy` runs it after a review of its own (1.5.20, hc 0.1.22).
- A `permissions.allow` rule `command(<prefix>)` does not take a command out of the sandbox: the command still fails there until it runs with `BypassSandbox: true` (1.5.20).
- herdr-bowtie's agy judge takes a user rule only when it names a program and a subcommand, such as `command(reviewer-control reply)`; `command(reviewer-control)` alone sends every call to its model (herdr-bowtie's `matches_user_allow_rule`, seen with agy 1.5.20).

## Its terminal screen and input line

- The input line is a box between two horizontal rules of `─` drawn in muted grey (`SGR 38;5;8`), starting with `>` in bright blue (`SGR 38;5;12`) (1.5.18, hc 0.1.20).
- The empty input line shows its placeholder (e.g. `Auto mode: edits & safe commands auto-approved (shift+tab to cycle)`) in the rule's muted grey (`SGR 38;5;8`), not `SGR 2` dim; typed text is drawn in the terminal's default foreground (1.5.18, hc 0.1.20).
- Multi-line typed text occupies additional rows inside the two rules before the bottom rule (1.5.18, hc 0.1.20).
- A long bracketed paste collapses in the input box to `[Pasted text #1 +<N> lines]` in the default foreground (1.5.18, hc 0.1.20).
- Earlier prompts in the transcript also start with `>` (bold blue `SGR 1;38;5;4`) under a shorter rule above the current input box, so the last `>` on the screen is the live box (1.5.18, hc 0.1.20).
- While working, `agy` keeps the input box visible with the terminal cursor visible (1.5.18, hc 0.1.20).
- Dialogs and panels (folder trust, `/model`, `/mcp`, `/help`) hide the terminal cursor (`ESC [ ? 25 l`); `/help`, `/model` and `/mcp` keep an empty `>` box visible above the panel while the panel takes keys (1.5.18, hc 0.1.20).
- `agy` has a `/new` command, and had a `/clear` one, says `agy changelog`; what they do was not seen, since the first run of a fresh home asks for a consent in the user's name (1.5.22).

## MCP servers and plugins

- Global MCP servers live in `~/.gemini/config/mcp_config.json` under `mcpServers`, managed by `agy mcp add|remove|list|enable|disable`; `ANTIGRAVITY_APP_DATA_DIR` and `XDG_CONFIG_HOME` do not redirect that path (1.5.18).
- `agy mcp add <name> <command>` writes `{"command": "...", "disabled": false}` without `args` or `type`; `agy mcp list` and `agy` also accept `{"command": "...", "args": []}` (1.5.18).
- Stdio servers use `command`, optional `args`, `env`, and `cwd`; HTTP servers use `url` (or legacy `serverUrl`) for Streamable HTTP (1.5.18).
- `agy` spawns global `~/.gemini/config/mcp_config.json` stdio MCP servers with the CLI's workspace directory as their working directory and inherits the CLI's environment variables (1.5.18).
- Workspace plugins live under `.agents/plugins/<name>/` (`plugin.json`, optional `mcp_config.json`, `hooks.json`, `rules/`, `skills/`); `agy` spawns a plugin's stdio MCP server with the plugin folder as its working directory and namespaces its server as `<plugin>_<server>` (1.5.18).
- Global plugins under `~/.gemini/config/plugins/<name>/` (`plugin.json` and `hooks.json` at the plugin root) are auto-discovered, enabled by default (unless `~/.gemini/config/config.json` sets `plugins.<name>.enabled` to `false`), and loaded by both `agy` TUI and `agy acp` (1.5.25).

## Hooks, ACP forks, and `/resume`

- `hooks.json` fires `SessionStart`, `PreInvocation`, `PreToolUse`, `PostToolUse`, `PostInvocation` and `Stop` with camelCase JSON on stdin (`conversationId`, `parentConversationId`, `hookEventName`, `lastUserInput`, `invocationNum`, `modelName`, `toolCall`) and expects JSON on stdout; subagent hooks carry a non-empty `parentConversationId` in the same `agy` process (1.5.25).
- `SessionStart` fires once before a new conversation's first model call; it does not fire on `/resume <id>` (1.5.25).
- `PreInvocation` fires before every model call in a turn with `invocationNum: 0` on the user prompt submission and `invocationNum >= 1` on tool-result continuations; returning `{"terminationBehavior":"terminate","injectSteps":[{"systemMessage":{"systemMessage":"","metadata":{"user_markdown":"..."}}}]}` blocks the turn before any model call and returns the pane to `done` (injecting `errorMessage` instead leaves the pane in `status=error`) (1.5.25).
- `PreToolUse` with matcher `"*"` runs before every tool call and accepts `{"decision":"allow"}` or `{"decision":"deny","reason":"..."}` (1.5.25).
- `PreToolUse` reads an answer with no `decision`, such as `{}`, as a denial (`tool call denied by pre-tool hook`), so a global plugin must answer `{"decision":"allow"}` to every call it lets through (1.5.26).
- `SessionStart`, `PreInvocation` and `Stop` take `{}` as "go on" (1.5.26).
- `agy acp --stdio` advertises `sessionCapabilities.fork` in `initialize` and forks a live TUI conversation via `session/fork` (`{"sessionId", "cwd"}`) without disturbing the TUI; it does not inherit the parent's model, so call `session/set_model` with the `modelId` from `transcript.jsonl` (1.5.25).
- `agy acp` runs without `--sandbox` by default, asks the client `session/request_permission` in `default` mode for commands and edits, cancels via `session/cancel`, closes via `session/close`, and reports `usage` (`inputTokens` excluding `cachedReadTokens`, `cachedReadTokens`, `cachedWriteTokens`, `outputTokens`) in the `session/prompt` result (1.5.25).
- Typing `/resume <id>` in the live TUI switches directly to `<id>` (including a conversation forked by `agy acp` after the TUI started) and logs `Starting conversation update stream for <id>` to the CLI log file open on fd 1 and fd 2 (`~/.gemini/antigravity-cli/log/cli-*.log`), or `conversation <id> not found` when missing (1.5.25).
- `agy conversations clean --yes <id>` deletes a saved conversation and its database from disk (1.5.25).
- Conversation transcripts live at `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl` with `step_index`, `type` (`USER_INPUT`, `PLANNER_RESPONSE`), `status` (`DONE`) and `model`; mid-turn tool-calling `PLANNER_RESPONSE` entries also carry `status: "DONE"` with a non-empty `tool_calls` array, while only the final response has no `tool_calls` (1.5.25).
