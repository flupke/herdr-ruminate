use std::env;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

use super::write_script;

fn emitted_script() -> String {
    let mut bytes = Vec::new();
    write_script(&mut bytes).expect("emit herdr-app-mod installer script");
    String::from_utf8(bytes).expect("installer script is UTF-8")
}

fn run_bash_script(script: &str, args: &[&str], app_home: &Path, path_env: Option<&str>) -> Output {
    let mut command = Command::new("bash");
    command
        .args(args)
        .env("HERDR_APP_HOME", app_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = path_env {
        command.env("PATH", path);
    }
    let mut child = command.spawn().expect("spawn bash");
    child
        .stdin
        .as_mut()
        .expect("stdin pipe")
        .write_all(script.as_bytes())
        .expect("write script");
    child.wait_with_output().expect("wait for bash")
}

fn find_program(name: &str) -> PathBuf {
    let path_var = env::var_os("PATH").expect("PATH is set");
    env::split_paths(&path_var)
        .map(|dir| dir.join(name))
        .find(|candidate| {
            candidate
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| panic!("{name} not found on PATH"))
}

fn write_keys(app_home: &Path, json: &str) {
    fs::write(app_home.join("keys.json"), json).expect("write keys.json");
}

#[test]
fn emitted_script_installs_and_uninstalls_client_only_mods() {
    let scratch = TempDir::new().expect("temp dir");
    let app_home = scratch.path().join("herdr-app");
    fs::create_dir_all(&app_home).expect("create app home");
    write_keys(&app_home, r#"{"global":{"ctrl-b x":"pane.close"}}"#);

    let script = emitted_script();
    let install = run_bash_script(&script, &[], &app_home, None);
    assert!(
        install.status.success(),
        "install failed: stdout={} stderr={}",
        String::from_utf8_lossy(&install.stdout),
        String::from_utf8_lossy(&install.stderr)
    );

    let launcher = app_home.join("mods/herdr-progressive-reviewer");
    let page = app_home.join("mods/herdr-progressive-reviewer-page");
    for mod_dir in [&launcher, &page] {
        let common = fs::read_to_string(mod_dir.join("common.js")).expect("read common.js");
        assert!(
            common.contains("export const REVIEWER = null;"),
            "client-only install must leave REVIEWER null: {common}"
        );
        assert!(mod_dir.join("main.js").is_file());
        assert!(mod_dir.join("mod.json").is_file());
    }
    let open_page_mode = fs::metadata(page.join("open-page.sh"))
        .expect("open-page.sh metadata")
        .permissions()
        .mode();
    assert_ne!(open_page_mode & 0o111, 0, "open-page.sh must be executable");

    let keys: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(app_home.join("keys.json")).expect("read keys"))
            .expect("parse keys.json");
    assert_eq!(
        keys["global"]["ctrl-b d"],
        "mod.open:herdr-progressive-reviewer"
    );
    assert_eq!(
        keys["global"]["ctrl-b o"],
        "mod.open:herdr-progressive-reviewer-page"
    );
    assert_eq!(keys["global"]["ctrl-b x"], "pane.close");

    let uninstall = run_bash_script(&script, &["-s", "uninstall"], &app_home, None);
    assert!(
        uninstall.status.success(),
        "uninstall failed: stderr={}",
        String::from_utf8_lossy(&uninstall.stderr)
    );
    assert!(!launcher.exists());
    assert!(!page.exists());
    let keys_after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(app_home.join("keys.json")).expect("read keys"))
            .expect("parse keys.json");
    assert!(keys_after["global"].get("ctrl-b d").is_none());
    assert!(keys_after["global"].get("ctrl-b o").is_none());
    assert_eq!(keys_after["global"]["ctrl-b x"], "pane.close");
}

#[test]
fn emitted_script_installs_mods_without_jq() {
    let scratch = TempDir::new().expect("temp dir");
    let app_home = scratch.path().join("herdr-app");
    let bin = scratch.path().join("bin");
    fs::create_dir_all(&app_home).expect("create app home");
    fs::create_dir_all(&bin).expect("create bin");
    write_keys(&app_home, r#"{"global":{}}"#);

    for program in [
        "bash", "mktemp", "mkdir", "cat", "chmod", "cp", "mv", "rm", "dirname", "basename", "sed",
    ] {
        symlink(find_program(program), bin.join(program)).expect("symlink tool");
    }

    let script = emitted_script();
    let install = run_bash_script(&script, &[], &app_home, Some(bin.to_str().expect("utf8")));
    assert!(
        install.status.success(),
        "install without jq failed: stdout={} stderr={}",
        String::from_utf8_lossy(&install.stdout),
        String::from_utf8_lossy(&install.stderr)
    );
    assert!(
        app_home
            .join("mods/herdr-progressive-reviewer/main.js")
            .is_file()
    );
    assert!(
        app_home
            .join("mods/herdr-progressive-reviewer-page/open-page.sh")
            .is_file()
    );
    let stdout = String::from_utf8_lossy(&install.stdout);
    assert!(
        stdout.contains("No jq:"),
        "expected manual keybinding hint without jq, got: {stdout}"
    );
}

#[test]
fn open_page_script_opens_url_directly_without_reviewer_control() {
    let scratch = TempDir::new().expect("temp dir");
    let app_home = scratch.path().join("herdr-app");
    fs::create_dir_all(&app_home).expect("create app home");

    let install = run_bash_script(&emitted_script(), &[], &app_home, None);
    assert!(install.status.success());

    let open_page = app_home.join("mods/herdr-progressive-reviewer-page/open-page.sh");
    let args_log = scratch.path().join("browser-args.txt");
    let browser = scratch.path().join("fake-browser.sh");
    fs::write(
        &browser,
        format!(
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$@\" >\"{}\"\n",
            args_log.display()
        ),
    )
    .expect("write fake browser");
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o755)).expect("chmod browser");

    let url = "http://100.64.0.1:8790/?token=abc";
    let ok = Command::new("bash")
        .arg(&open_page)
        .arg(url)
        .env("BROWSER", format!("{} --new-tab", browser.display()))
        .output()
        .expect("run open-page.sh");
    assert!(
        ok.status.success(),
        "open-page.sh failed: stderr={}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let recorded = fs::read_to_string(&args_log).expect("read recorded browser args");
    assert_eq!(recorded, format!("--new-tab\n{url}\n"));

    let missing = Command::new("bash")
        .arg(&open_page)
        .arg(url)
        .env("BROWSER", "no-such-browser-xyz")
        .output()
        .expect("run open-page.sh with missing browser");
    assert!(!missing.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr).trim(),
        "no-such-browser-xyz did not start: not found"
    );

    let failing = Command::new("bash")
        .arg(&open_page)
        .arg(url)
        .env("BROWSER", "false")
        .output()
        .expect("run open-page.sh with failing browser");
    assert!(!failing.status.success());
    assert_eq!(
        String::from_utf8_lossy(&failing.stderr).trim(),
        "false failed (exit 1)"
    );
}

#[test]
fn checkout_installer_embeds_reviewer_path_only_when_binary_is_executable() {
    let scratch = TempDir::new().expect("temp dir");
    let checkout = scratch.path().join("checkout");
    let app_home = scratch.path().join("herdr-app");
    fs::create_dir_all(&app_home).expect("create app home");

    for file in super::FILES {
        let dest = checkout.join(file.path);
        fs::create_dir_all(dest.parent().expect("file has parent dir")).expect("create parent dir");
        fs::write(&dest, file.content).expect("write embedded file");
        if file.executable {
            fs::set_permissions(&dest, fs::Permissions::from_mode(0o755)).expect("chmod file");
        }
    }

    let installer = checkout.join("scripts/herdr-app-mod");
    let without_bin = Command::new(&installer)
        .arg("install")
        .env("HERDR_APP_HOME", &app_home)
        .output()
        .expect("install without bin/reviewer");
    assert!(without_bin.status.success());
    let common_without =
        fs::read_to_string(app_home.join("mods/herdr-progressive-reviewer/common.js"))
            .expect("read common.js");
    assert!(common_without.contains("export const REVIEWER = null;"));

    let bin_dir = checkout.join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");
    let fake_reviewer = bin_dir.join("reviewer");
    fs::write(&fake_reviewer, "#!/usr/bin/env bash\n").expect("write fake reviewer");
    fs::set_permissions(&fake_reviewer, fs::Permissions::from_mode(0o755)).expect("chmod reviewer");

    let with_bin = Command::new(&installer)
        .arg("install")
        .env("HERDR_APP_HOME", &app_home)
        .output()
        .expect("install with bin/reviewer");
    assert!(with_bin.status.success());
    let common_with =
        fs::read_to_string(app_home.join("mods/herdr-progressive-reviewer/common.js"))
            .expect("read common.js");
    let expected = format!(
        "export const REVIEWER = {};",
        serde_json::to_string(fake_reviewer.to_str().expect("utf8")).expect("json string")
    );
    assert!(
        common_with.contains(&expected),
        "expected {expected} in {common_with}"
    );
}
