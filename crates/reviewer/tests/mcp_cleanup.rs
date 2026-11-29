use std::fs;
use std::process::Command;

use test_case::test_case;

#[test_case(false; "default_user_paths")]
#[test_case(true; "custom_user_paths")]
fn cleanup_removes_only_herdr_reviewer_and_preserves_other_servers(custom_paths: bool) {
    let directory = tempfile::tempdir().unwrap();
    let user_home = directory.path().join("home");
    let (codex_dir, claude_dir) = if custom_paths {
        (
            directory.path().join("codex"),
            directory.path().join("claude"),
        )
    } else {
        (user_home.join(".codex"), user_home.clone())
    };
    let antigravity_dir = user_home.join(".gemini/config");
    let antigravity_cli_dir = user_home.join(".gemini/antigravity-cli");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::create_dir_all(&claude_dir).unwrap();
    fs::create_dir_all(&antigravity_dir).unwrap();
    fs::create_dir_all(&antigravity_cli_dir).unwrap();

    let codex_file = codex_dir.join("config.toml");
    let claude_file = claude_dir.join(".claude.json");
    let antigravity_file = antigravity_dir.join("mcp_config.json");
    let grants_file = antigravity_cli_dir.join("settings.json");

    fs::write(
        &codex_file,
        "model = \"gpt-6.1-sol\"\n\n[mcp_servers.herdr_reviewer]\ncommand = \"/bin/reviewer-mcp\"\nargs = []\n\n[mcp_servers.other]\ncommand = \"/bin/other\"\n",
    )
    .unwrap();
    fs::write(
        &claude_file,
        "{\n  \"mcpServers\": {\n    \"herdr_reviewer\": {\"type\": \"stdio\", \"command\": \"/bin/reviewer-mcp\", \"args\": []},\n    \"other\": {\"type\": \"stdio\", \"command\": \"/bin/other\"}\n  }\n}\n",
    )
    .unwrap();
    fs::write(
        &antigravity_file,
        "{\n  \"mcpServers\": {\n    \"herdr_reviewer\": {\"command\": \"/bin/reviewer-mcp\", \"args\": []},\n    \"other\": {\"command\": \"/bin/other\"}\n  }\n}\n",
    )
    .unwrap();

    fs::write(
        &grants_file,
        "{\n  \"model\": \"Gemini 4 Neon (XHigh)\",\n  \"permissions\": {\"allow\": [\"command(gh)\", \"mcp(herdr_reviewer/submit_question)\", \"mcp(herdr_reviewer/reply)\", \"mcp(herdr_reviewer_other/tool)\", \"command(reviewer-control reply)\"], \"deny\": [\"command(rm)\"]}\n}\n",
    )
    .unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_reviewer-control"));
    command
        .arg("mcp-cleanup")
        .env("HOME", &user_home)
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR");
    if custom_paths {
        command
            .env("CODEX_HOME", &codex_dir)
            .env("CLAUDE_CONFIG_DIR", &claude_dir);
    }

    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let codex_after = fs::read_to_string(&codex_file).unwrap();
    let claude_after = fs::read_to_string(&claude_file).unwrap();
    let antigravity_after = fs::read_to_string(&antigravity_file).unwrap();
    let grants_after = fs::read_to_string(&grants_file).unwrap();
    let grants: serde_json::Value = serde_json::from_str(&grants_after).unwrap();
    assert_eq!(
        grants["permissions"]["allow"],
        serde_json::json!([
            "command(gh)",
            "mcp(herdr_reviewer_other/tool)",
            "command(reviewer-control reply)",
            "command(reviewer-control get-new-messages)",
            "command(reviewer-control list-threads)",
            "command(reviewer-control get-thread)",
            "command(reviewer-control submit-question)",
            "command(reviewer-control submit-conclusion)",
            "command(reviewer-control revise-question)",
            "command(reviewer-control agents)"
        ]),
        "{grants_after}"
    );
    assert_eq!(
        grants["permissions"]["deny"],
        serde_json::json!(["command(rm)"])
    );
    assert_eq!(grants["model"], "Gemini 4 Neon (XHigh)");

    for (name, content) in [
        ("codex", &codex_after),
        ("claude", &claude_after),
        ("antigravity", &antigravity_after),
    ] {
        assert!(!content.contains("herdr_reviewer"), "{name}:\n{content}");
        assert!(content.contains("other"), "{name}:\n{content}");
    }

    let second = command.output().unwrap();
    assert!(second.status.success());
    assert_eq!(fs::read_to_string(&codex_file).unwrap(), codex_after);
    assert_eq!(fs::read_to_string(&claude_file).unwrap(), claude_after);
    assert_eq!(
        fs::read_to_string(&antigravity_file).unwrap(),
        antigravity_after
    );
    assert_eq!(fs::read_to_string(&grants_file).unwrap(), grants_after);
}

#[test]
fn cleanup_leaves_antigravity_settings_without_legacy_grants_byte_for_byte() {
    let directory = tempfile::tempdir().unwrap();
    let user_home = directory.path().join("home");
    let settings_dir = user_home.join(".gemini/antigravity-cli");
    fs::create_dir_all(&settings_dir).unwrap();
    let settings = settings_dir.join("settings.json");
    let original = "{\"permissions\":{\"allow\":[\"command(gh)\"]},\"editorMode\":\"vim\"}";
    fs::write(&settings, original).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .args(["mcp-cleanup", "antigravity"])
        .env("HOME", &user_home)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&settings).unwrap(), original);
}

#[test]
fn cleanup_never_creates_missing_client_directories_or_files() {
    let directory = tempfile::tempdir().unwrap();
    let user_home = directory.path().join("home");
    fs::create_dir(&user_home).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .arg("mcp-cleanup")
        .env("HOME", &user_home)
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!user_home.join(".codex").exists());
    assert!(!user_home.join(".claude.json").exists());
    assert!(!user_home.join(".gemini").exists());
}

#[test]
fn cleanup_for_an_uninstall_removes_the_grants_of_the_reviewer_s_tools_and_adds_none() {
    let directory = tempfile::tempdir().unwrap();
    let user_home = directory.path().join("home");
    let settings_dir = user_home.join(".gemini/antigravity-cli");
    fs::create_dir_all(&settings_dir).unwrap();
    let settings = settings_dir.join("settings.json");
    fs::write(
        &settings,
        r#"{"permissions":{"allow":["command(gh)","mcp(herdr_reviewer/reply)","command(reviewer-control reply)","command(reviewer-control-other x)"]}}"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .args(["mcp-cleanup", "--uninstall", "antigravity"])
        .env("HOME", &user_home)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        after["permissions"]["allow"],
        serde_json::json!(["command(gh)", "command(reviewer-control-other x)"])
    );
}
