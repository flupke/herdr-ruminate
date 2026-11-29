use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const RENAMED_TOOLS: &[&str] = &[
    "get-new-messages",
    "list-threads",
    "get-thread",
    "submit-question",
    "revise-question",
    "submit-conclusion",
];

const SCANNED: &[&str] = &[
    ".agents/skills",
    "crates",
    "tests/tui/src",
    "tests/tui/examples",
    "tests/explore-page",
    "herdr-app-mod",
    "scripts",
];

const SKIPPED_DIRECTORIES: &[&str] = &[
    "target",
    "node_modules",
    "testdata",
    "tests",
    ".claude-plugin",
];

const SCANNED_FILES: &[&str] = &["README.md", "AGENTS.md", "CONTEXT.md"];

const TEXT_EXTENSIONS: &[&str] = &[
    "md", "rs", "ts", "json", "toml", "py", "js", "mjs", "html", "sh",
];

const FILES_IN_THE_REPOSITORY_AT_LEAST: usize = 100;

#[test]
fn the_cli_still_names_every_command_the_scan_looks_for() {
    let output = Command::new(env!("CARGO_BIN_EXE_reviewer-control"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(output.stdout).unwrap();
    for command in RENAMED_TOOLS {
        assert!(help.contains(command), "{command} missing from:\n{help}");
    }
}

#[test]
fn skills_prompts_and_messages_use_the_cli_names_of_the_reviewer_s_tools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for scanned in SCANNED {
        collect(&root.join(scanned), &mut files);
    }
    files.extend(SCANNED_FILES.iter().map(|name| root.join(name)));
    assert!(
        files.len() >= FILES_IN_THE_REPOSITORY_AT_LEAST,
        "the scan reached only {} files: is the repository root right?",
        files.len()
    );
    let mut found = Vec::new();
    for path in &files {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            if let Some(name) = old_name_in(line) {
                found.push(format!(
                    "{}:{}: {name}",
                    path.strip_prefix(&root).unwrap_or(path).display(),
                    number + 1
                ));
            }
        }
    }
    assert!(
        found.is_empty(),
        "old MCP tool names; use the reviewer-control command names:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_scan_finds_old_names_in_prose_and_strings_but_not_in_function_names() {
    assert_eq!(
        old_name_in("call `get_new_messages` first"),
        Some("get_new_messages".into())
    );
    assert_eq!(
        old_name_in(r#"tool: "submit_question","#),
        Some("submit_question".into())
    );
    assert_eq!(
        old_name_in("mcp__herdr_reviewer__reply"),
        Some("mcp__herdr_reviewer__".into())
    );
    assert_eq!(old_name_in("fn list_threads(args: Vec<String>)"), None);
    assert_eq!(old_name_in("parse_get_thread(args)"), None);
    assert_eq!(old_name_in("run `reviewer-control get-thread`"), None);
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !SKIPPED_DIRECTORIES.contains(&name.as_str()) {
                collect(&path, files);
            }
        } else if is_scanned_file(&path, &name) {
            files.push(path);
        }
    }
}

fn is_scanned_file(path: &Path, name: &str) -> bool {
    let text = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| TEXT_EXTENSIONS.contains(&extension));
    text && !speaks_the_wire_protocol(name)
}

fn speaks_the_wire_protocol(test_file: &str) -> bool {
    test_file == "tests.rs" || test_file.ends_with(".tests.rs") || test_file.ends_with(".test.ts")
}

fn old_name_in(line: &str) -> Option<String> {
    if line.contains("mcp__herdr_reviewer__") {
        return Some("mcp__herdr_reviewer__".into());
    }
    RENAMED_TOOLS.iter().find_map(|command| {
        let old = command.replace('-', "_");
        line.match_indices(&old)
            .any(|(start, _)| is_prose_word(line, start, start + old.len()))
            .then_some(old)
    })
}

fn is_prose_word(line: &str, start: usize, end: usize) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let before = line[..start].chars().next_back();
    let after = line[end..].chars().next();
    !before.is_some_and(word)
        && !after.is_some_and(|c| word(c) || c == '(')
        && !line[..start].ends_with("fn ")
        && !line[..start].ends_with("::")
}
