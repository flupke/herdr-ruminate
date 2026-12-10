.PHONY: build check check-changed check-with-e2e complexity fmt lint test e2e-tui e2e-explore explore-client-check e2e-explore-deps explore-gallery explore-page explore-script explore-types vision install install-machines install-mods mutants uninstall

build:
	set -e; \
	if [ "$$(uname -s)" = Linux ] && cargo zigbuild --help >/dev/null 2>&1; then \
		target="$$(uname -m)-unknown-linux-gnu"; \
		cargo zigbuild --release --locked -p reviewer --bins --target "$$target.2.28"; \
		out="target/$$target/release"; \
	else \
		cargo build --release --locked -p reviewer --bins; \
		out=target/release; \
	fi; \
	mkdir -p bin; \
	for binary in reviewer reviewer-control; do \
		cp "$$out/$$binary" "bin/$$binary.new"; \
		mv -f "bin/$$binary.new" "bin/$$binary"; \
	done
	rm -f bin/reviewer-mcp

# The checks come in levels, cheapest first; AGENTS.md says when to run which.
# They all build with the same flags, so they share one build cache, and so do the Explore page's
# standalone tools, which build the server the page's e2e tests run.
lint test check check-changed check-with-e2e e2e-tui e2e-explore explore-script explore-gallery explore-page: export RUSTFLAGS = -Dwarnings

# Level 1: types and lints of every target, the Explore page's client included, and the
# complexity gate.
lint: complexity explore-client-check
	cargo clippy --workspace --all-targets
	cargo run --quiet --locked -p check-changed -- --check-map

# Level 2, with CRATES: the unit tests of those crates (`make test CRATES="review-explore-page-settings"`).
# Level 3, without: every unit test of the workspace, doc tests included.
# The reviewer's tests run the fake agent's program, which no test of theirs builds.
CRATES ?=
test:
	cargo build --locked -p reviewer-fake-agent
ifeq ($(strip $(CRATES)),)
	cargo test --workspace --doc
	cargo nextest run --workspace
else
	cargo nextest run $(foreach crate,$(CRATES),-p $(crate))
endif

# Formats the code, once a feature is complete. No check fails on formatting.
fmt:
	cargo fmt --all
	cargo fmt --manifest-path tests/tui/Cargo.toml

# Every level in one run but the Explore page's e2e tests and `make vision`. AGENTS.md, step 5,
# says which gate a change runs.
check: lint
	$(MAKE) test CRATES=
	$(MAKE) e2e-tui

# Only the checks that the files changed since CHECK_BASE, a jj revision (the change's parent
# by default), reach: crates/check-changed says which. CHECK_CHANGED_ARGS=--dry-run lists them.
# Its unit tests run with nextest, without doc tests, unless every check runs.
CHECK_BASE ?= @-
check-changed:
	MAKE='$(MAKE)' cargo run --quiet --locked -p check-changed -- --base '$(CHECK_BASE)' $(CHECK_CHANGED_ARGS)

# `make check`, then the Explore page's e2e tests.
check-with-e2e: check
	$(MAKE) e2e-explore

# The sessions install the reviewer's fake agent built in tests/tui's workspace, whose `fake-agent` is
# herdr-common's checkout beside this one, as the tests' own: the root workspace's comes from git.
e2e-tui:
	cargo build --locked -p reviewer --bin reviewer --bin reviewer-control
	cargo build --locked --manifest-path tests/tui/Cargo.toml -p reviewer-fake-agent --bin reviewer-fake-agent
	cargo clippy --locked --manifest-path tests/tui/Cargo.toml --all-targets
	REVIEWER_BIN_PATH="$(CURDIR)/target/debug/reviewer" cargo nextest run --locked --manifest-path tests/tui/Cargo.toml

# The e2e tests of the Explore page (https://github.com/tester-army/e2e): the reviewer's journeys,
# each step an exact action, with no model (the `explore-page-tools` skill). E2E_ARGS go to
# `e2e run`.
EXPLORE_E2E = tests/explore-page

$(EXPLORE_E2E)/node_modules/.installed: $(EXPLORE_E2E)/package-lock.json
	cd $(EXPLORE_E2E) && npm ci --no-audit --no-fund
	touch $@

# Installs the npm packages only: for the e2e tests, the gallery and the MCP server
# (tests/explore-page/mcp.sh).
e2e-explore-deps: $(EXPLORE_E2E)/node_modules/.installed

# Checks the page's client against the TypeScript declarations of its socket's messages, with
# the Nix shell's TypeScript; part of `make lint`.
explore-client-check:
	tsc -p $(EXPLORE_E2E)/tsconfig.client.json

# Checks the page's client, then runs the e2e tests.
e2e-explore: explore-client-check e2e-explore-deps
	cargo build --locked -p review-explore-page-server
	$(EXPLORE_E2E)/run.sh $(E2E_ARGS)

# Screenshots of every state of the Explore page, at each width and theme, with a contact sheet
# (the `explore-page-tools` skill). GALLERY_DIR, GALLERY_COMPARE, GALLERY_WIDTHS and
# GALLERY_STATES go to the script through the environment.
explore-gallery: e2e-explore-deps
	cargo build --locked -p review-explore-page-server
	node $(EXPLORE_E2E)/gallery/gallery.ts

# Runs a throwaway Playwright script, SCRIPT, against a fresh session of the standalone server,
# and prints its output and the paths of its screenshots (the `explore-page-tools` skill);
# without SCRIPT, prints how to write one, the runner's header, and fails without building. SCRIPT_DATA,
# SCRIPT_WIDTH, SCRIPT_THEME and SCRIPT_OUT go to the runner through the environment.
ifeq ($(SCRIPT),)
explore-script:
	@awk '!/^\/\//{exit} {sub(/^\/\/ ?/, ""); print}' $(EXPLORE_E2E)/script.ts; exit 2
else
explore-script: e2e-explore-deps
	cargo build --locked -p review-explore-page-server
	SCRIPT='$(SCRIPT)' node $(EXPLORE_E2E)/script.ts
endif

# Serve the Explore page alone, with a fixed question. Templates and assets are read from disk,
# and an open page reloads when one changes. EXPLORE_PAGE_ARGS go to the server
# (`EXPLORE_PAGE_ARGS='--data rich'` serves the gallery's long round).
explore-page:
	cargo run --locked -p review-explore-page-server -- --port 8790 --token dev --dev crates/review-explore-page $(EXPLORE_PAGE_ARGS)

# Writes the TypeScript declarations of the Explore page's socket messages from their Rust
# types (crates/review-explore-page/assets/client/types.ts); `make check` fails while the
# committed file differs from them.
explore-types:
	EXPLORE_TYPES=write cargo test --locked -p review-explore-page typescript

# Builds the vision MCP server and the reviewer it runs, and says how an agent uses it
# (the `visual-testing` skill). `.mcp.json` registers the server through scripts/vision-mcp.
vision:
	cargo build --locked -p reviewer --bin reviewer --bin reviewer-control
	cargo build --locked --manifest-path tests/tui/Cargo.toml -p reviewer-tui-tests --bin reviewer-vision -p reviewer-fake-agent --bin reviewer-fake-agent
	touch tests/tui/target/debug/reviewer-vision
	@tests/tui/target/debug/reviewer-vision --help

complexity:
	@report="$$(cccc --lang rust crates | jq -r '[.files[] | .path as $$path | .functions[] | recurse(.children[]?) | select(.cyclomatic > 10 or .cognitive > 15) | { path: $$path, line, name, cognitive, cyclomatic }] | sort_by([-.cyclomatic, -.cognitive, .path, .line]) | if length == 0 then empty else ("Cognitive\tCyclomatic\tFunction", (.[] | "\(.cognitive)\t\(.cyclomatic)\t\(.path):\(.line) \(.name)")) end')" || exit; \
	if [ -n "$$report" ]; then printf '%s\n' "$$report"; exit 1; fi

mutants:
	cargo mutants --workspace --test-workspace=true --test-tool=nextest

# The reviewer's Claude Code plugin (crates/claude-hooks), whose hooks tell run-ahead what the
# agent does: its marketplace is a directory of the installed folder (this checkout, or the
# build that another machine took from it), and its hooks run that folder's reviewer-control.
# An agent started before the install runs without them until it restarts.
# The reviewer's Codex plugin (crates/codex-hooks) is written in bin/codex-plugin, its hook
# trusted in the Codex home's config.toml; a Codex session loaded before the install runs
# without it until Codex's daemon loads it again.
# The herdr-app mods (herdr-app-mod/) open the review pane on its key, ctrl-b d unless
# REVIEW_KEY names another, and its Explore page on ctrl-b o unless REVIEW_PAGE_KEY does
# (scripts/herdr-app-mod). The uninstall also unlinks the Herdr plugin that installs before
# herdr-app linked, when Herdr is there.
# REVIEWER_LINK points to the installed reviewer, so that a window on another computer can open
# the review pane beside an agent of this machine, and its page (herdr-app-mod/common.js,
# LINKED_REVIEWER).
# On a machine without `codex` on PATH, reviewer-control skips Codex's plugin, with a note (the
# `install-check` skill).
# CONTROL_LINK puts `reviewer-control` on PATH (~/.local/bin) so agents call it directly without
# any MCP server registration, and `mcp-cleanup` removes legacy `herdr_reviewer` MCP entries and
# grants Antigravity reviewer-control's commands where it granted the old MCP tools; uninstall's
# `mcp-cleanup --uninstall` removes both kinds of grants.
# Last, `restart-reviewers` restarts the open reviewers of the installed path that run a binary
# the install replaced, each in its pane (crates/reviewer-restart); a sandboxed reviewer, which
# runs another path, stays.
CLAUDE_MARKETPLACE = herdr-progressive-reviewer
CLAUDE_PLUGIN = progressive-reviewer@$(CLAUDE_MARKETPLACE)
REVIEWER_LINK = $${XDG_DATA_HOME:-$$HOME/.local/share}/herdr-progressive-reviewer/reviewer
CONTROL_LINK = $$HOME/.local/bin/reviewer-control
MACHINES ?= all

# Builds and installs without running the checks: run the gate (AGENTS.md, step 5) first.
install: build
	scripts/install-here
	scripts/install-machines $(MACHINES)

install-machines: build
	scripts/install-machines $(MACHINES)

# Installs only the herdr-app mods without building the Rust binaries, for client computers
# viewing review panes on other machines.
install-mods:
	scripts/herdr-app-mod install

uninstall:
	scripts/herdr-app-mod uninstall
	link="$(REVIEWER_LINK)"; rm -f "$$link"; rmdir "$$(dirname "$$link")" 2>/dev/null || true
	control="$(CONTROL_LINK)"; rm -f "$$control"
	if command -v herdr >/dev/null; then herdr plugin unlink herdr.progressive-reviewer || true; fi
	claude plugin uninstall $(CLAUDE_PLUGIN)
	claude plugin marketplace remove $(CLAUDE_MARKETPLACE)
	bin/reviewer-control codex-plugin uninstall
	bin/reviewer-control antigravity-plugin uninstall
	bin/reviewer-control mcp-cleanup --uninstall
