use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;

fn script(folder: &Path, script: &str) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let program = folder.join(PROGRAM);
    fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn replace(program: PathBuf, limit: Duration) -> Result<Replacement, String> {
    HerdrBowtie::at(program).replace(
        Swap::Start,
        &PaneId("w:p1".into()),
        limit,
        &EventCanceller::default(),
    )
}

const GUARD: Duration = Duration::from_secs(60);

#[test]
fn the_command_on_the_path_comes_before_the_installed_one() {
    let folder = tempfile::tempdir().unwrap();
    let (bin, data) = (folder.path().join("bin"), folder.path().join("data"));
    let find = || HerdrBowtie::among(bin.as_os_str(), Some(data.clone()));

    assert!(!find().is_installed());
    let installed = script(&data.join("herdr-bowtie/bin"), "exit 4");
    assert_eq!(find().program(), Some(&installed));
    let on_path = script(&bin, "exit 4");
    assert_eq!(find().program(), Some(&on_path));
}

#[test]
fn a_command_that_takes_too_long_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let slow = script(folder.path(), "exec sleep 600");

    let error = replace(slow, Duration::ZERO).unwrap_err();

    assert!(error.contains("did not answer within 0 s"), "{error}");
}

#[test]
fn a_stopped_command_ends_before_the_start_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let pid = folder.path().join("pid");
    assert!(Command::new("mkfifo").arg(&pid).status().unwrap().success());
    let program = script(
        folder.path(),
        &format!("echo $$ > '{}'; exec sleep 600", pid.display()),
    );
    let stop = EventCanceller::default();

    let running = {
        let stop = stop.clone();
        thread::spawn(move || {
            let pid = fs::read_to_string(pid).unwrap();
            stop.cancel();
            pid.trim().to_owned()
        })
    };
    let stopped =
        HerdrBowtie::at(program).replace(Swap::Start, &PaneId("w:p1".into()), GUARD, &stop);

    assert_eq!(stopped, Err(crate::STOPPED.into()));
    let pid = running.join().unwrap();
    let alive = Command::new("kill").args(["-0", &pid]).output().unwrap();
    assert!(!alive.status.success(), "the command still runs");
}

#[test]
fn a_failure_without_a_reason_names_its_status() {
    let folder = tempfile::tempdir().unwrap();

    let error = replace(script(folder.path(), "exit 7"), GUARD).unwrap_err();

    assert!(error.contains('7'), "{error}");
}

#[test]
fn an_answer_that_names_no_terminal_is_an_error() {
    let folder = tempfile::tempdir().unwrap();

    let result = replace(script(folder.path(), "echo replaced"), GUARD);

    assert!(result.unwrap_err().contains("named no terminal"));
}

#[test]
fn a_herdr_bowtie_without_the_subcommand_holds_no_worker() {
    let folder = tempfile::tempdir().unwrap();
    let earlier = script(
        folder.path(),
        "echo 'herdr-bowtie: usage:' >&2; echo '  herdr-bowtie daemon' >&2; exit 1",
    );

    assert_eq!(replace(earlier, GUARD), Ok(Replacement::NotAWorker));
}
