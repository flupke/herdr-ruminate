use std::os::unix::fs::symlink;

use tempfile::TempDir;

use super::*;

const USER: u32 = 1000;
// SIGINT, SIGTERM, SIGHUP and SIGUSR1, as a reviewer that restarts catches them.
const CATCHES_RESTART: &str = "0000000000004203";
// SIGINT, SIGTERM and SIGHUP only, as a reviewer from before restarts catches them.
const CATCHES_STOP_ONLY: &str = "0000000000004003";

struct Machine {
    dir: TempDir,
}

impl Machine {
    fn new() -> Self {
        let machine = Self {
            dir: TempDir::new().unwrap(),
        };
        fs::create_dir_all(machine.path("proc")).unwrap();
        fs::create_dir_all(machine.path("checkout/bin")).unwrap();
        fs::write(machine.installed(), "new build").unwrap();
        machine
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn installed(&self) -> PathBuf {
        self.path("checkout/bin/reviewer")
    }

    fn old_build(&self) -> PathBuf {
        let old = self.path("old-reviewer");
        fs::write(&old, "old build").unwrap();
        old
    }

    fn process(&self, pid: u32, program: &Path, uid: u32, caught: &str, exe: &Path) {
        let process = self.path(&format!("proc/{pid}"));
        fs::create_dir_all(&process).unwrap();
        let mut cmdline = program.as_os_str().as_encoded_bytes().to_vec();
        cmdline.extend_from_slice(b"\0--focused-terminal\0t1\0");
        fs::write(process.join("cmdline"), cmdline).unwrap();
        fs::write(
            process.join("status"),
            format!(
                "Name:\treviewer\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\nSigBlk:\t0000000000000000\nSigIgn:\t0000000000001000\nSigCgt:\t{caught}\n"
            ),
        )
        .unwrap();
        symlink(exe, process.join("exe")).unwrap();
        symlink(self.path("checkout"), process.join("cwd")).unwrap();
    }

    fn outdated(&self) -> Vec<Outdated> {
        Processes {
            root: self.path("proc"),
            uid: USER,
        }
        .outdated(&Installed::at(&self.installed()).unwrap())
        .unwrap()
    }
}

#[test]
fn finds_reviewers_of_the_installed_path_that_run_a_replaced_binary() {
    let machine = Machine::new();
    let old = machine.old_build();
    machine.process(300, &machine.installed(), USER, CATCHES_STOP_ONLY, &old);
    machine.process(42, &machine.installed(), USER, CATCHES_RESTART, &old);

    assert_eq!(
        machine.outdated(),
        [Outdated::Restartable(42), Outdated::Unrestartable(300)]
    );
}

#[test]
fn leaves_a_reviewer_that_runs_the_installed_binary() {
    let machine = Machine::new();
    machine.process(
        42,
        &machine.installed(),
        USER,
        CATCHES_RESTART,
        &machine.installed(),
    );

    assert_eq!(machine.outdated(), []);
}

#[test]
fn leaves_a_sandboxed_reviewer_that_runs_another_path() {
    let machine = Machine::new();
    let sandboxed = machine.path("checkout/target/debug/reviewer");
    fs::create_dir_all(sandboxed.parent().unwrap()).unwrap();
    fs::write(&sandboxed, "new build").unwrap();
    machine.process(42, &sandboxed, USER, CATCHES_RESTART, &machine.old_build());

    assert_eq!(machine.outdated(), []);
}

#[test]
fn leaves_the_reviewers_of_another_user() {
    let machine = Machine::new();
    machine.process(
        42,
        &machine.installed(),
        USER + 1,
        CATCHES_RESTART,
        &machine.old_build(),
    );

    assert_eq!(machine.outdated(), []);
}

#[test]
fn finds_a_reviewer_started_through_a_link_to_the_installed_path() {
    let machine = Machine::new();
    // As the Herdr plugin's root or the reviewer's data link name it.
    let link = machine.path("plugin");
    symlink(machine.path("checkout"), &link).unwrap();
    machine.process(
        42,
        &link.join("bin/reviewer"),
        USER,
        CATCHES_RESTART,
        &machine.old_build(),
    );

    assert_eq!(machine.outdated(), [Outdated::Restartable(42)]);
}

#[test]
fn finds_a_reviewer_started_by_a_path_relative_to_its_directory() {
    let machine = Machine::new();
    machine.process(
        42,
        Path::new("bin/reviewer"),
        USER,
        CATCHES_RESTART,
        &machine.old_build(),
    );

    assert_eq!(machine.outdated(), [Outdated::Restartable(42)]);
}

#[test]
fn skips_entries_that_are_no_process_or_ended_while_read() {
    let machine = Machine::new();
    fs::create_dir_all(machine.path("proc/self")).unwrap();
    fs::create_dir_all(machine.path("proc/7")).unwrap();
    machine.process(
        42,
        &machine.installed(),
        USER,
        CATCHES_RESTART,
        &machine.old_build(),
    );

    assert_eq!(machine.outdated(), [Outdated::Restartable(42)]);
}

#[test]
fn reads_the_real_user_and_the_caught_restart_signal_of_a_status() {
    let status = "Name:\treviewer\nUmask:\t0022\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\nSigQ:\t0/127000\nSigPnd:\t0000000000000000\nShdPnd:\t0000000000000000\nSigBlk:\t0000000000000000\nSigIgn:\t0000000000000200\nSigCgt:\t0000000180004203\n";

    assert_eq!(
        Status::parse(status),
        Some(Status {
            uid: 1000,
            catches_restart: true
        })
    );
}

#[test]
fn a_status_whose_ignored_signals_hold_the_restart_signal_does_not_catch_it() {
    let status =
        "Uid:\t1000\t1000\t1000\t1000\nSigIgn:\t0000000000000200\nSigCgt:\t0000000180004003\n";

    assert_eq!(
        Status::parse(status).map(|status| status.catches_restart),
        Some(false)
    );
}
