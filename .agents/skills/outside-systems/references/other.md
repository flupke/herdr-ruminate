# Other outside systems

## Browsers

- Browsers keep cookies by host name, not by port: a cookie set by one port of `127.0.0.1` goes to every server on that address, and any of them can set cookies under the same names (version not recorded).
- A self-signed HTTPS certificate makes every phone warn, and needs an exception for each new certificate (version not recorded).

## Terminals

- While an application captures the mouse, the terminal's own selection does not reach it; Shift and a drag still makes the terminal's own selection (version not recorded).
- A terminal may or may not report a modifier such as Alt on the moves of a drag: only the press's modifier is reliable (version not recorded).

## Ratatui

- Ratatui's word wrapper returns rows, not where it broke a line, and drops the space it broke at (version not recorded).

## Volta

- Volta links every tool it installs, `~/.volta/bin/codex` among them, to one `volta-shim`, which picks the tool by the name it runs under; the package itself is under `<volta home>/tools/image/packages/<package>/bin/` (2.0.2).

## Linux

- A `flock` is held per open file: a thread that opens and locks the same file twice waits forever (version not recorded).
- A TCP port on localhost is open to every local user, who can forge a request; a directory under `$XDG_RUNTIME_DIR` is the user's alone (version not recorded).
