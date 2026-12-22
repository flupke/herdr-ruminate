use super::*;

fn process(argv: Option<&[&str]>) -> PaneProcess {
    PaneProcess {
        pid: 1,
        name: String::new(),
        argv: argv.map(|argv| argv.iter().map(|argument| (*argument).to_owned()).collect()),
    }
}

fn started_by(argv: &[&str]) -> StartedBy {
    StartedBy::of(&[process(Some(argv))])
}

#[test]
fn herdr_bowtie_s_agents_are_known_by_their_arguments_on_any_machine() {
    for argv in [
        &[
            "claude",
            "--model",
            "opus",
            "--settings",
            "/home/other/.local/share/herdr-bowtie/agents/master/7/claude-settings.json",
        ][..],
        &[
            "claude",
            "--resume",
            "s1",
            "--fork-session",
            "--settings",
            "/data/herdr-bowtie/agents/7/claude-settings.json",
        ],
        &[
            "bwrap",
            "--",
            "agy",
            "--settings",
            "/data/herdr-bowtie/agents/master/7/agy.json",
        ],
        &[
            "codex",
            "--no-daemon",
            "--add-dir",
            "/tmp/work",
            "--add-dir",
            "/home/other/.local/state/herdr-bowtie/prompts/master/7",
        ],
    ] {
        assert_eq!(started_by(argv), StartedBy::HerdrBowtie, "{argv:?}");
    }
}

#[test]
fn an_agent_that_only_works_on_herdr_bowtie_s_files_is_someone_else_s() {
    for argv in [
        &["claude"][..],
        &[
            "claude",
            "--settings",
            "/home/a/src/herdr-bowtie/settings.json",
        ],
        &["claude", "--add-dir", "/home/a/src/herdr-bowtie"],
        &[
            "claude",
            "/data/herdr-bowtie/agents/master/7/claude-settings.json",
        ],
    ] {
        assert_eq!(started_by(argv), StartedBy::SomeoneElse, "{argv:?}");
    }
}

#[test]
fn a_process_without_arguments_tells_nothing_but_another_one_beside_it_does() {
    let unnamed = process(None);
    let worker = process(Some(&[
        "claude",
        "--settings",
        "/d/herdr-bowtie/agents/7/s.json",
    ]));

    assert_eq!(StartedBy::of(&[]), StartedBy::Unknown);
    assert_eq!(
        StartedBy::of(std::slice::from_ref(&unnamed)),
        StartedBy::Unknown
    );
    assert_eq!(StartedBy::of(&[unnamed, worker]), StartedBy::HerdrBowtie);
}
