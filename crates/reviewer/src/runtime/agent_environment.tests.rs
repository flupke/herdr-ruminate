use super::*;

fn variables(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).into(), (*value).into()))
        .collect()
}

#[test]
fn the_agent_adds_its_variables_and_its_values_win() {
    let own = variables(&[
        ("HC_TERMINAL_ID", "t9"),
        ("PATH", "/core/bin"),
        ("TERM", "xterm"),
    ]);
    let agent = variables(&[("PATH", "/user/bin"), ("TYPESAFE_API_KEY", "k")]);

    let adopted = adopted(own, agent, Vec::new()).unwrap();

    let expected: BTreeMap<_, _> = variables(&[
        ("HC_TERMINAL_ID", "t9"),
        ("PATH", "/user/bin"),
        ("TERM", "xterm"),
        ("TYPESAFE_API_KEY", "k"),
    ])
    .into_iter()
    .collect();
    assert_eq!(adopted, expected);
}

#[test]
fn the_fresh_shell_overrides_stale_agent_values_while_agent_only_variables_stay() {
    let own = variables(&[
        ("HC_TERMINAL_ID", "t9"),
        ("PATH", "/core/bin"),
        ("TERM", "xterm-ghostty"),
        ("SHLVL", "1"),
    ]);
    let agent = variables(&[
        ("EDITOR", "vi"),
        ("TYPESAFE_API_KEY", "stale"),
        ("DIRENV_DIR", "-/repo"),
        ("PATH", "/nix/store/old/bin"),
    ]);
    let shell = variables(&[
        ("EDITOR", "nvim"),
        ("TYPESAFE_API_KEY", "fresh"),
        ("GITHUB_PERSONAL_ACCESS_TOKEN", "ghp_fresh"),
        ("PATH", "/home/u/bin:/usr/bin"),
        ("TERM", "dumb"),
        ("SHLVL", "2"),
        (shell::DUMP_ENV, "nonce"),
    ]);

    let adopted = adopted(own, agent, shell).unwrap();

    let expected: BTreeMap<_, _> = variables(&[
        ("DIRENV_DIR", "-/repo"),
        ("EDITOR", "nvim"),
        ("GITHUB_PERSONAL_ACCESS_TOKEN", "ghp_fresh"),
        ("HC_TERMINAL_ID", "t9"),
        ("PATH", "/home/u/bin:/usr/bin"),
        ("SHLVL", "1"),
        ("TERM", "xterm-ghostty"),
        ("TYPESAFE_API_KEY", "fresh"),
    ])
    .into_iter()
    .collect();
    assert_eq!(adopted, expected);
}

#[test]
fn the_pane_keeps_its_own_folder_and_terminal_identity() {
    let own = variables(&[
        ("PWD", "/repo"),
        ("TERM", "xterm-ghostty"),
        ("COLORTERM", "truecolor"),
        ("SHLVL", "1"),
    ]);
    let agent = variables(&[
        ("PWD", "/elsewhere"),
        ("OLDPWD", "/before"),
        ("_", "/bin/claude"),
    ]);
    let shell = variables(&[
        ("PWD", "/home/u"),
        ("TERM", "xterm"),
        ("COLORTERM", "24bit"),
        ("SHLVL", "2"),
    ]);

    assert_eq!(adopted(own, agent, shell), None);
}

#[test]
fn nothing_changes_once_the_pane_has_the_adopted_variables() {
    let agent = variables(&[("DIRENV_DIR", "-/repo"), ("EDITOR", "vi")]);
    let shell = variables(&[("EDITOR", "vim"), ("PATH", "/user/bin")]);
    let first = adopted(
        variables(&[("PATH", "/core/bin")]),
        agent.clone(),
        shell.clone(),
    )
    .unwrap();

    assert_eq!(adopted(first, agent, shell), None);
}

#[test]
fn of_a_variable_a_source_has_twice_the_first_wins_and_runs_once() {
    let agent = variables(&[("EDITOR", "vi"), ("EDITOR", "vim")]);
    let first = adopted(Vec::new(), agent.clone(), Vec::new()).unwrap();

    assert_eq!(first.get(&OsString::from("EDITOR")), Some(&"vi".into()));
    assert_eq!(adopted(first, agent, Vec::new()), None);

    let shell = variables(&[("EDITOR", "nvim"), ("EDITOR", "nano")]);
    let second = adopted(Vec::new(), Vec::new(), shell.clone()).unwrap();

    assert_eq!(second.get(&OsString::from("EDITOR")), Some(&"nvim".into()));
    assert_eq!(adopted(second, Vec::new(), shell), None);
}
