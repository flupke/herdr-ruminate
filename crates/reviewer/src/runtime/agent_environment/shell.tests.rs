use std::fs;
use std::io::{BufRead, BufReader, Cursor};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use tempfile::TempDir;

use super::*;

fn write_executable(directory: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let path = directory.join(name);
    fs::write(&path, body).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn dump_and_extract_ignore_noise_and_keep_multiline_and_equals_values() {
    let mut output = b"welcome banner\n\x1b[31mnoise\x1b[0m\0".to_vec();
    write_dump(
        &mut output,
        b"nonce42",
        [
            (OsString::from(DUMP_ENV), OsString::from("nonce42")),
            (OsString::from("HC_TERMINAL_ID"), OsString::from("t1")),
            (OsString::from("HERDR_PANE_ID"), OsString::from("p1")),
            (
                OsString::from("HERDR_REVIEWER_PORT"),
                OsString::from("59123"),
            ),
            (OsString::from("TYPESAFE_API_KEY"), OsString::from("k=v")),
            (OsString::from("MULTI"), OsString::from("line1\nline2")),
        ],
    )
    .unwrap();
    output.extend_from_slice(b"trailing noise after exit");

    let payload = extract(&output, "nonce42").unwrap();
    let parsed = process_environment::parse(payload);

    assert_eq!(
        parsed,
        [
            (
                OsString::from("HERDR_REVIEWER_PORT"),
                OsString::from("59123"),
            ),
            (OsString::from("TYPESAFE_API_KEY"), OsString::from("k=v")),
            (OsString::from("MULTI"), OsString::from("line1\nline2")),
        ]
    );
}

#[test]
fn extract_rejects_wrong_nonce_or_truncated_output() {
    let mut output = Vec::new();
    write_dump(
        &mut output,
        b"nonce42",
        [(OsString::from("EDITOR"), OsString::from("nvim"))],
    )
    .unwrap();

    assert_eq!(extract(&output, "other"), None);
    let truncated = &output[..output.len() - 1];
    assert_eq!(extract(truncated, "nonce42"), None);
}

#[test]
fn read_until_markers_stops_at_the_byte_limit() {
    let mut input = vec![b'x'; 64];
    write_dump(
        &mut input,
        b"n1",
        [(OsString::from("EDITOR"), OsString::from("nvim"))],
    )
    .unwrap();

    assert!(matches!(
        read_until_markers(&mut Cursor::new(&input), "n1", 32),
        Err(ReadError::OutputTooLarge)
    ));
    let payload = read_until_markers(&mut Cursor::new(&input), "n1", input.len()).unwrap();
    assert_eq!(
        process_environment::parse(&payload),
        [(OsString::from("EDITOR"), OsString::from("nvim"))]
    );
}

#[test]
fn exec_line_quotes_paths_for_posix_and_fish_shells() {
    let path = Path::new("/tmp/a b/it's\\bin/reviewer");

    assert_eq!(
        ShellKind::PosixInteractive.exec_line(path),
        OsString::from(r"exec '/tmp/a b/it'\''s\bin/reviewer'")
    );
    assert_eq!(
        ShellKind::Fish.exec_line(path),
        OsString::from(r"exec '/tmp/a b/it\'s\\bin/reviewer'")
    );
}

#[test]
fn read_until_markers_retries_interrupted_reads() {
    struct InterruptedOnce<R> {
        interrupted: bool,
        inner: R,
    }

    impl<R: Read> Read for InterruptedOnce<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.inner.read(buf)
        }
    }

    let mut input = Vec::new();
    write_dump(
        &mut input,
        b"n1",
        [(OsString::from("EDITOR"), OsString::from("nvim"))],
    )
    .unwrap();
    let mut reader = InterruptedOnce {
        interrupted: false,
        inner: Cursor::new(input),
    };

    let payload = read_until_markers(&mut reader, "n1", MAX_PROBE_BYTES).unwrap();

    assert_eq!(
        process_environment::parse(&payload),
        [(OsString::from("EDITOR"), OsString::from("nvim"))]
    );
}

#[test]
fn read_command_reports_timeout_and_exit_failures() {
    let directory = TempDir::new().unwrap();
    let hanging_shell = write_executable(
        directory.path(),
        "hang-shell",
        "#!/bin/sh\nwhile true; do :; done\n",
    );
    let timeout_error = read_command(
        hanging_shell.as_os_str(),
        &mut shell_command(hanging_shell.as_os_str(), Path::new("/bin/true")),
        Duration::ZERO,
    )
    .unwrap_err()
    .to_string();
    assert!(
        timeout_error.contains("timed out after 0s"),
        "got: {timeout_error}"
    );

    let failing_shell = write_executable(directory.path(), "fail-shell", "#!/bin/sh\nexit 17\n");
    let exit_error = read_command(
        failing_shell.as_os_str(),
        &mut shell_command(failing_shell.as_os_str(), Path::new("/bin/true")),
        Duration::from_secs(5),
    )
    .unwrap_err()
    .to_string();
    assert!(
        exit_error.contains("exited with status 17"),
        "got: {exit_error}"
    );

    let silent_shell = write_executable(directory.path(), "silent-shell", "#!/bin/sh\nexit 0\n");
    let silent_error = read_command(
        silent_shell.as_os_str(),
        &mut shell_command(silent_shell.as_os_str(), Path::new("/bin/true")),
        Duration::from_secs(5),
    )
    .unwrap_err()
    .to_string();
    assert!(
        silent_error.contains("exited without returning its environment"),
        "got: {silent_error}"
    );
}

#[test]
fn finish_child_kills_descendants_in_the_child_process_group() {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg("( echo ready; sleep 600; echo survived ) & wait")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, "ready\n");

    finish_child(&mut child, true);

    let mut rest = Vec::new();
    stdout.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}
