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
    fs::create_dir_all(&codex_dir).unwrap();
    fs::create_dir_all(&claude_dir).unwrap();
    fs::create_dir_all(&antigravity_dir).unwrap();

    let codex_file = codex_dir.join("config.toml");
    let claude_file = claude_dir.join(".claude.json");
    let antigravity_file = antigravity_dir.join("mcp_config.json");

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
