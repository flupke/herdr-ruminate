use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::Command;
use std::thread;

use tempfile::TempDir;

fn write_executable(directory: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = directory.join(name);
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn serve_one_terminal_place(socket_path: &Path) -> thread::JoinHandle<()> {
    let listener = UnixListener::bind(socket_path).unwrap();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let request: serde_json::Value = serde_json::from_str(&line).unwrap();
        let response = serde_json::json!({
            "jsonrpc": "2.0",
            "id": request["id"],
            "result": {
                "address": "t1",
                "labels": {
                    "herdr.space": "s1",
                    "herdr.tab": "tab1",
                }
            }
        });
        writeln!(stream, "{response}").unwrap();
        let _ = stream.flush();
    })
}

#[test]
fn reviewer_skips_the_shell_probe_under_vision() {
    let directory = TempDir::new().unwrap();
    let touched = directory.path().join("shell-ran");
    let fake_shell = write_executable(
        directory.path(),
        "zsh",
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", touched.display()),
    );

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer"))
        .env("HC_TERMINAL_SOCKET", directory.path().join("missing.sock"))
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT")
        .env_remove("HC_TERMINAL_ID")
        .env("HERDR_REVIEWER_VISION", "1")
        .env("SHELL", &fake_shell)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("HC_TERMINAL_ID is not set"),
        "expected reviewer to take the herdr-core path without probing the shell, got: {stderr}"
    );
    assert!(
        !touched.exists(),
        "vision runs must not invoke the user's shell"
    );
}

#[test]
fn reviewer_probes_a_noisy_shell_once_and_adopts_its_variables_after_reexec() {
    let directory = TempDir::new().unwrap();
    let socket = directory.path().join("hc.sock");
    let server = serve_one_terminal_place(&socket);
    let invocations = directory.path().join("invocations");
    let seen_env = directory.path().join("seen-env");
    let fake_bin = directory.path().join("bin");
    fs::create_dir(&fake_bin).unwrap();
    write_executable(
        &fake_bin,
        "jj",
        &format!(
            concat!(
                "#!/bin/sh\n",
                "printf 'SHELL_PROBE_VALUE=%s\\n' \"$SHELL_PROBE_VALUE\" > '{}'\n",
                "exit 1\n",
            ),
            seen_env.display()
        ),
    );
    let fake_shell = write_executable(
        directory.path(),
        "zsh",
        &format!(
            concat!(
                "#!/bin/sh\n",
                "echo ran >> '{}'\n",
                "echo 'noisy startup banner'\n",
                "echo 'noisy startup warning' >&2\n",
                "export SHELL_PROBE_VALUE=loaded\n",
                "export PATH='{}:'$PATH\n",
                "shift\n",
                "exec sh -c \"$1\"\n",
            ),
            invocations.display(),
            fake_bin.display()
        ),
    );

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer"))
        .current_dir(directory.path())
        .env("HC_TERMINAL_SOCKET", &socket)
        .env("HC_TERMINAL_ID", "t1")
        .env("HOME", directory.path())
        .env("XDG_CONFIG_HOME", directory.path().join("config"))
        .env("XDG_STATE_HOME", directory.path().join("state"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_REVIEWER_VISION")
        .env_remove("HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT")
        .env_remove("SHELL_PROBE_VALUE")
        .env("SHELL", &fake_shell)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    let runs = fs::read_to_string(&invocations)
        .unwrap_or_else(|error| panic!("shell did not run ({error}); stderr: {stderr}"));
    assert_eq!(runs.lines().count(), 1, "stderr: {stderr}");
    let seen = fs::read_to_string(&seen_env)
        .unwrap_or_else(|error| panic!("fake jj did not run ({error}); stderr: {stderr}"));
    assert_eq!(seen, "SHELL_PROBE_VALUE=loaded\n");
    server.join().unwrap();
}

#[test]
fn reviewer_detaches_the_shell_probe_from_the_controlling_terminal() {
    let directory = TempDir::new().unwrap();
    let report = directory.path().join("tty-check");
    let fake_shell = write_executable(
        directory.path(),
        "zsh",
        &format!(
            concat!(
                "#!/bin/sh\n",
                "if (exec </dev/tty) 2>/dev/null; then\n",
                "  echo attached > '{}'\n",
                "else\n",
                "  echo detached > '{}'\n",
                "fi\n",
                "shift\n",
                "exec sh -c \"$1\"\n",
            ),
            report.display(),
            report.display()
        ),
    );

    let script = concat!(
        "import fcntl, os, pty, subprocess, sys, termios\n",
        "reviewer, fake_shell, sock = sys.argv[1:4]\n",
        "master, slave = pty.openpty()\n",
        "pid = os.fork()\n",
        "if pid == 0:\n",
        "    os.close(master)\n",
        "    os.setsid()\n",
        "    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)\n",
        "    os.dup2(slave, 0); os.dup2(slave, 1); os.dup2(slave, 2)\n",
        "    os.close(slave)\n",
        "    env = dict(os.environ)\n",
        "    for key in ('HERDR_SOCKET_PATH', 'HERDR_REVIEWER_VISION', 'HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT', 'HC_TERMINAL_ID'):\n",
        "        env.pop(key, None)\n",
        "    env['HC_TERMINAL_SOCKET'] = sock\n",
        "    env['SHELL'] = fake_shell\n",
        "    subprocess.run([reviewer], env=env, check=False)\n",
        "    attrs = termios.tcgetattr(0)\n",
        "    termios.tcsetattr(0, termios.TCSANOW, attrs)\n",
        "    os._exit(0)\n",
        "os.close(slave)\n",
        "while True:\n",
        "    try:\n",
        "        if not os.read(master, 4096): break\n",
        "    except OSError:\n",
        "        break\n",
        "os.close(master)\n",
        "_, status = os.waitpid(pid, 0)\n",
        "sys.exit(os.waitstatus_to_exitcode(status))\n",
    );

    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(env!("CARGO_BIN_EXE_reviewer"))
        .arg(&fake_shell)
        .arg(directory.path().join("missing.sock"))
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "PTY parent check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&report).unwrap(), "detached\n");
}

#[test]
fn reviewer_reports_why_a_failing_shell_environment_was_not_loaded() {
    let directory = TempDir::new().unwrap();
    let failing_shell = write_executable(directory.path(), "zsh", "#!/bin/sh\nexit 17\n");

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer"))
        .env("HC_TERMINAL_SOCKET", directory.path().join("missing.sock"))
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_REVIEWER_VISION")
        .env_remove("HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT")
        .env_remove("HC_TERMINAL_ID")
        .env("SHELL", &failing_shell)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Could not load shell environment from")
            && stderr.contains("exited with status 17"),
        "expected stderr to report the shell probe failure, got: {stderr}"
    );
}

#[test]
fn reviewer_reports_shell_probe_failure_when_ui_fails_to_open() {
    let directory = TempDir::new().unwrap();
    let repo = directory.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let status = Command::new("git")
        .arg("init")
        .arg("-q")
        .current_dir(&repo)
        .status()
        .unwrap();
    assert!(status.success());

    let socket = directory.path().join("hc.sock");
    let server = serve_one_terminal_place(&socket);
    let failing_shell = write_executable(directory.path(), "zsh", "#!/bin/sh\nexit 17\n");

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer"))
        .current_dir(&repo)
        .env("HC_TERMINAL_SOCKET", &socket)
        .env("HC_TERMINAL_ID", "t1")
        .env("HOME", directory.path())
        .env("XDG_CONFIG_HOME", directory.path().join("config"))
        .env("XDG_STATE_HOME", directory.path().join("state"))
        .env("HERDR_REVIEWER_TIMINGS", directory.path())
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_REVIEWER_VISION")
        .env_remove("HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT")
        .env("SHELL", &failing_shell)
        .output()
        .unwrap();

    server.join().unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Is a directory"),
        "expected failure inside Runtime::run()'s open_ui(), got: {stderr}"
    );
    assert!(
        stderr.contains("Could not load shell environment from")
            && stderr.contains("exited with status 17"),
        "expected stderr to keep the shell probe failure when opening the UI fails, got: {stderr}"
    );
}
