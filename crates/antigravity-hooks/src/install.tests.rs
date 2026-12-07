use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::{PLUGIN, install_in, is_installed, plugin_dir, uninstall_in};

#[test]
fn install_writes_manifest_and_hooks_and_uninstall_removes_the_plugin() {
    let home = tempfile::tempdir().unwrap();
    let control = Path::new("/opt/it's/bin/reviewer-control");

    assert!(!is_installed(home.path()));
    install_in(home.path(), control).unwrap();
    assert!(is_installed(home.path()));

    let dir = plugin_dir(home.path());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest, json!({"name": PLUGIN}));

    let hooks: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("hooks.json")).unwrap()).unwrap();
    let expected_command = "'/opt/it'\\''s/bin/reviewer-control' antigravity-hook";
    assert_eq!(
        hooks[PLUGIN]["SessionStart"][0]["command"],
        expected_command
    );
    assert_eq!(
        hooks[PLUGIN]["PreInvocation"][0]["command"],
        expected_command
    );
    assert_eq!(hooks[PLUGIN]["PreToolUse"][0]["matcher"], "*");
    assert_eq!(
        hooks[PLUGIN]["PreToolUse"][0]["hooks"][0]["command"],
        expected_command
    );
    assert_eq!(hooks[PLUGIN]["Stop"][0]["command"], expected_command);

    let other = home.path().join(".gemini/config/plugins/other-plugin");
    fs::create_dir_all(&other).unwrap();
    uninstall_in(home.path()).unwrap();
    assert!(!is_installed(home.path()));
    assert!(!dir.exists());
    assert!(other.is_dir());
    uninstall_in(home.path()).unwrap();
}

#[test]
fn disabled_plugin_in_config_json_counts_as_not_installed() {
    let home = tempfile::tempdir().unwrap();
    install_in(home.path(), Path::new("/bin/reviewer-control")).unwrap();
    assert!(is_installed(home.path()));

    let config = home.path().join(".gemini/config/config.json");
    fs::write(
        &config,
        json!({"plugins": {PLUGIN: {"enabled": false}}}).to_string(),
    )
    .unwrap();
    assert!(!is_installed(home.path()));

    fs::write(
        &config,
        json!({"plugins": {PLUGIN: {"enabled": true}}}).to_string(),
    )
    .unwrap();
    assert!(is_installed(home.path()));
}
