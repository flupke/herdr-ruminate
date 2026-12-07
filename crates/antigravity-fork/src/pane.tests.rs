use std::ffi::OsString;

use super::{ParsedArgs, parse_arguments, sanitize_env};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn parses_add_dir_model_effort_and_remote_agent_flags() {
    let parsed = parse_arguments(&args(&[
        "--add-dir",
        "/extra/a",
        "--add-dir=/extra/b",
        "--model",
        "gemini-4-carbon",
        "--effort=low",
        "--gemini-dir=.custom-gemini",
        "--app-data-dir",
        "custom-cli",
        "--remote-agent",
    ]));
    assert_eq!(
        parsed,
        ParsedArgs {
            add_dirs: vec!["/extra/a".into(), "/extra/b".into()],
            gemini_dir: Some(".custom-gemini".into()),
            app_data_dir: Some("custom-cli".into()),
            model: Some("gemini-4-carbon".into()),
            effort: Some("low".into()),
            remote_agent: true,
        }
    );
    assert_eq!(
        parsed.combined_model().as_deref(),
        Some("gemini-4-carbon-low")
    );
    assert_eq!(
        parsed.acp_arguments(),
        vec![
            OsString::from("acp"),
            OsString::from("--stdio"),
            OsString::from("--add-dir"),
            OsString::from("/extra/a"),
            OsString::from("--add-dir"),
            OsString::from("/extra/b"),
            OsString::from("--gemini-dir"),
            OsString::from(".custom-gemini"),
            OsString::from("--app-data-dir"),
            OsString::from("custom-cli"),
        ]
    );
}

#[test]
fn sanitize_env_strips_session_and_pane_vars_while_keeping_reviewer_port_and_home() {
    let env: Vec<(OsString, OsString)> = [
        ("HOME", "/home/u"),
        ("PATH", "/usr/bin"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ("HERDR_REVIEWER_PORT", "19283"),
        ("HERDR_PANE_ID", "pane-1"),
        ("HERDR_SOCKET_PATH", "/tmp/herdr.sock"),
        ("HC_TERMINAL_ID", "term-1"),
        ("HC_TERMINAL_SOCKET", "/tmp/hc.sock"),
        ("ANTIGRAVITY_CONVERSATION_ID", "conv-1"),
        ("ANTIGRAVITY_LS_ADDRESS", "127.0.0.1:9999"),
    ]
    .into_iter()
    .map(|(k, v)| (OsString::from(k), OsString::from(v)))
    .collect();

    let kept: Vec<(String, String)> = sanitize_env(&env)
        .into_iter()
        .map(|(k, v)| (k.into_string().unwrap(), v.into_string().unwrap()))
        .collect();
    assert_eq!(
        kept,
        vec![
            ("HOME".into(), "/home/u".into()),
            ("PATH".into(), "/usr/bin".into()),
            ("XDG_RUNTIME_DIR".into(), "/run/user/1000".into()),
            ("HERDR_REVIEWER_PORT".into(), "19283".into()),
        ]
    );
}
