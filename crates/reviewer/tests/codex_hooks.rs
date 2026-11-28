use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;

use agent_hooks::{AgentHooks, Heard, HookDirectory, HookedAgent, OtherPrompts};
use herdr_client::protocol::{AgentPort as _, PaneId};
use review_api::{Endpoint, Response, Server};
use review_test_support::codex::{
    AppServer, CodexHome, Provider, new_session, prompt, wait_output,
};
use review_test_support::{GUARD, PrivateHerdrServer, TestPort};

const BLOCKED: &str = "The test reviewer stopped this prompt";

#[test]
fn the_codex_plugin_s_hook_hears_a_typed_prompt_and_blocks_text_left_in_the_input_box() {
    let codex = CodexHome::new();
    let port = TestPort::new();
    let endpoint = Endpoint::for_repository(&codex.workspace(), Some(port.number())).unwrap();
    let (named, sessions) = mpsc::channel();
    let _api = Server::start(endpoint, move |request| {
        let _ = named.send(request.agent_session.clone());
        request.respond(Ok(Response::Threads(Vec::new())));
        Ok(())
    })
    .unwrap();
    let provider = Provider::start(&codex);
    plugin(&codex, "install");
    let runtime = tempfile::tempdir().unwrap();
    let path = path_with_control();
    let port_str = port.number().to_string();
    let _daemon = AppServer::start(
        &codex,
        &provider,
        &[
            ("XDG_RUNTIME_DIR", runtime.path().as_os_str()),
            ("HERDR_PANE_ID", OsStr::new("w:elsewhere")),
            ("HERDR_SOCKET_PATH", OsStr::new("/run/other-herdr.sock")),
            ("SHELL", OsStr::new("/bin/sh")),
            ("PATH", path.as_os_str()),
            (review_api::PORT_ENV, OsStr::new(&port_str)),
        ],
    );
    let herdr = PrivateHerdrServer::start(&codex.workspace());
    let pane = codex.start_tui(&herdr, &["--remote", "unix://"]);
    let hooks = AgentHooks::listen(&HookDirectory::for_server(
        runtime.path(),
        std::path::Path::new(&herdr.environment()[OsStr::new("HERDR_SOCKET_PATH")]),
    ))
    .unwrap();
    let session = || {
        sessions
            .recv_timeout(GUARD)
            .expect("the agent called no reviewer tool")
            .expect("the call named no agent session")
    };

    prompt(&herdr, &pane, "call the reviewer");
    let earlier = session();
    new_session(&herdr, &pane);
    prompt(&herdr, &pane, "call the reviewer");
    let current = session();
    assert_ne!(current, earlier);
    hooks.name_session(&pane, &current);
    let agent = herdr.client().get_agent(&pane).unwrap().unwrap();
    let codex_agent = hooks
        .hooked(&herdr.client(), &agent)
        .expect("the plugin's hook ran in the agent's session");
    assert_eq!(
        codex_agent,
        HookedAgent::Codex {
            session: current.clone()
        }
    );

    let alone = hooks.expect_prompt(&codex_agent, "typed alone", BLOCKED, OtherPrompts::Block);
    prompt(&herdr, &pane, "typed alone");
    assert_eq!(alone.wait(GUARD), Some(Heard::Submitted));
    drop(alone);
    wait_output(&herdr, &pane, "Answered: typed alone");

    let reply = hooks.expect_prompt(&codex_agent, "a reply", BLOCKED, OtherPrompts::Block);
    leave_in_input_box(&herdr, &pane, "my words");
    prompt(&herdr, &pane, "a reply");
    assert_eq!(
        reply.wait(GUARD),
        Some(Heard::Joined {
            left: "my words".into()
        })
    );
    drop(reply);
    wait_output(&herdr, &pane, "Blocked by hook");
    wait_output(&herdr, &pane, BLOCKED);

    let resume = hooks.expect_resume(&codex_agent, &earlier, BLOCKED);
    leave_in_input_box(&herdr, &pane, "more words");
    prompt(&herdr, &pane, &format!("/resume {earlier}"));
    assert_eq!(
        resume.wait(GUARD),
        Some(Heard::Blocked {
            prompt: format!("more words/resume {earlier}")
        })
    );
    drop(resume);

    let after = hooks.expect_prompt(&codex_agent, "still here", BLOCKED, OtherPrompts::Block);
    prompt(&herdr, &pane, "still here");
    assert_eq!(after.wait(GUARD), Some(Heard::Submitted));
    wait_output(&herdr, &pane, "Answered: still here");

    plugin(&codex, "uninstall");
    assert_uninstalled(&codex);
}

fn assert_uninstalled(codex: &CodexHome) {
    let config = fs::read_to_string(codex.home().join("config.toml")).unwrap();
    let workspace = codex.workspace();
    let canonical = fs::canonicalize(&workspace).unwrap_or_else(|_| workspace.clone());
    let without_workspace = config
        .replace(workspace.to_string_lossy().as_ref(), "")
        .replace(canonical.to_string_lossy().as_ref(), "");
    assert!(
        !without_workspace.contains("progressive-reviewer")
            && !without_workspace.contains("herdr-progressive-reviewer"),
        "the plugin, its marketplace and its trust are gone:\n{config}"
    );
}

fn path_with_control() -> OsString {
    let control_dir = Path::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .parent()
        .unwrap();
    let mut path = OsString::from(control_dir);
    if let Some(inherited) = std::env::var_os("PATH") {
        path.push(":");
        path.push(inherited);
    }
    path
}

fn leave_in_input_box(herdr: &PrivateHerdrServer, pane: &PaneId, text: &str) {
    herdr.run_cli(&["pane", "send-text", &pane.0, text]);
    wait_output(herdr, pane, text);
}

fn plugin(codex: &CodexHome, action: &str) {
    let status = Command::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .args(["codex-plugin", action])
        .envs(codex.environment())
        .status()
        .unwrap();
    assert!(status.success(), "codex-plugin {action}: {status}");
}
