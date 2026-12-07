use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Machine {
    directory: tempfile::TempDir,
}

impl Machine {
    fn new() -> Self {
        let directory = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        fs::create_dir(directory.path().join("bin")).unwrap();
        fs::create_dir(directory.path().join("path")).unwrap();
        fs::create_dir(directory.path().join("home")).unwrap();
        fs::hard_link(
            env!("CARGO_BIN_EXE_reviewer-control"),
            directory.path().join("bin/reviewer-control"),
        )
        .unwrap();
        Self { directory }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.directory.path().join(path)
    }

    fn with_agy(self) -> Self {
        let agy = self.path("path/agy");
        fs::write(&agy, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).unwrap();
        self
    }

    fn plugin(&self, action: &str) -> Output {
        Command::new(self.path("bin/reviewer-control"))
            .args(["antigravity-plugin", action])
            .env("PATH", self.path("path"))
            .env("HOME", self.path("home"))
            .output()
            .unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn exists(path: &Path) -> bool {
    path.try_exists().unwrap()
}

#[test]
fn without_agy_on_the_path_the_plugin_is_skipped_with_a_note() {
    let machine = Machine::new();

    let output = machine.plugin("install");

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("no `agy` on PATH, skipped the plugin"),
        "{}",
        stderr(&output)
    );
    assert!(!exists(&machine.path("home/.gemini")));

    let output = machine.plugin("uninstall");
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn with_agy_on_the_path_install_writes_the_plugin_and_uninstall_removes_it() {
    let machine = Machine::new().with_agy();
    let plugin = machine.path("home/.gemini/config/plugins/herdr-progressive-reviewer");

    let output = machine.plugin("install");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(exists(&plugin.join("plugin.json")));
    assert!(exists(&plugin.join("hooks.json")));

    let hooks = fs::read_to_string(plugin.join("hooks.json")).unwrap();
    let control = machine.path("bin/reviewer-control");
    assert!(
        hooks.contains(&format!("'{}' antigravity-hook", control.display())),
        "hooks.json points to reviewer-control: {hooks}"
    );

    let output = machine.plugin("uninstall");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!exists(&plugin));
}
