use super::sed;
use super::shell::Word;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    NotReading,
    // Without `--ignore-working-copy`, jj snapshots the working copy and records an operation.
    Snapshot,
}

const PLAIN: &[&str] = &[
    "rg", "grep", "ls", "cat", "head", "tail", "wc", "find", "pwd", "nl", "cut", "diff",
];
const JJ_SUBCOMMANDS: &[&[&str]] = &[
    &["log"],
    &["diff"],
    &["show"],
    &["st"],
    &["status"],
    &["evolog"],
    &["interdiff"],
    &["root"],
    &["file", "show"],
    &["file", "list"],
];
enum Global {
    Flag(&'static str),
    Valued(&'static str),
}

const JJ_GLOBALS: &[Global] = &[
    Global::Flag("--ignore-working-copy"),
    Global::Flag("--no-pager"),
    Global::Flag("--quiet"),
    Global::Valued("--at-op"),
    Global::Valued("--at-operation"),
    Global::Valued("--color"),
];
const GIT_READING_PREFIXES: &[&str] = &["--text", "--filter"];
const GIT_SUBCOMMANDS: &[&str] = &[
    "log",
    "diff",
    "show",
    "status",
    "blame",
    "ls-files",
    "cat-file",
    "rev-parse",
    "grep",
    "merge-base",
];
// git's `-c` can set the pager or a diff program, and `-C` reads another repository's
// configuration.
const GIT_GLOBALS: &[Global] = &[
    Global::Flag("--no-pager"),
    Global::Flag("-P"),
    Global::Flag("--no-optional-locks"),
];
const WRITING_OPTIONS: &[&str] = &[
    "--config",
    "--config-file",
    "--config-toml",
    "--tool",
    "--pre",
    "--hostname-bin",
    "--output",
    "--open-files-in-pager",
    "--ext-diff",
    "--textconv",
    "--filters",
    "-exec",
    "-execdir",
    "-delete",
    "-ok",
    "-okdir",
    "-fprint",
    "-fprint0",
    "-fprintf",
    "-fls",
];

pub(super) fn refusal(words: &[Word]) -> Option<Refusal> {
    let (name, arguments) = words.split_first()?;
    let reads = match name.text.as_str() {
        _ if arguments.iter().any(|word| writes(&word.text)) => false,
        "jj" => return jj_refusal(arguments),
        "git" => {
            !arguments.iter().any(|word| git_writes(&word.text))
                && subcommand(arguments, GIT_GLOBALS)
                    .is_some_and(|rest| GIT_SUBCOMMANDS.contains(&rest[0].text.as_str()))
        }
        "sed" => sed::prints_only(arguments),
        name => PLAIN.contains(&name),
    };
    (!reads).then_some(Refusal::NotReading)
}

const REVIEWER_CONTROL: &str = "reviewer-control";
const REVIEWER_SUBMITS: &[&str] = &["submit-question", "submit-conclusion"];
const REVIEWER_SUBMIT_VALUED: &[&str] = &["--review", "--port", "--file", "--json"];
const REVIEWER_SUBMIT_FLAGS: &[&str] = &["--schema", "--help", "-h"];

pub(super) fn is_reviewer_allowed(words: &[Word]) -> bool {
    if is_reviewer_submit_subcommand(words) {
        return true;
    }
    let Some((name, arguments)) = words.split_first() else {
        return false;
    };
    if name.text != REVIEWER_CONTROL {
        return false;
    }
    match arguments.first().map(|word| word.text.as_str()) {
        Some("-h" | "--help" | "help") => arguments.len() == 1,
        Some("agents") => {
            arguments.len() == 1
                || (arguments.len() == 2 && matches!(arguments[1].text.as_str(), "-h" | "--help"))
        }
        _ => false,
    }
}

pub(super) fn is_reviewer_submit_subcommand(words: &[Word]) -> bool {
    let Some((name, arguments)) = words.split_first() else {
        return false;
    };
    name.text == REVIEWER_CONTROL
        && arguments
            .first()
            .is_some_and(|sub| REVIEWER_SUBMITS.contains(&sub.text.as_str()))
        && valid_submit_args(&arguments[1..])
}

pub(super) fn is_reviewer_submit_invocation(words: &[Word]) -> bool {
    is_reviewer_submit_subcommand(words)
        && !words[2..]
            .iter()
            .any(|word| REVIEWER_SUBMIT_FLAGS.contains(&word.text.as_str()))
}

fn valid_submit_args(arguments: &[Word]) -> bool {
    let mut index = 0;
    while let Some(word) = arguments.get(index) {
        if word.globs {
            return false;
        }
        if REVIEWER_SUBMIT_FLAGS.contains(&word.text.as_str()) {
            index += 1;
        } else if REVIEWER_SUBMIT_VALUED.contains(&word.text.as_str()) {
            if arguments.get(index + 1).is_none_or(|value| value.globs) {
                return false;
            }
            index += 2;
        } else {
            return false;
        }
    }
    true
}

fn writes(word: &str) -> bool {
    WRITING_OPTIONS.contains(&option_name(word))
}

// git takes a prefix of a long option for that option when no other option starts with it,
// and `git grep -O` opens the matches in a program.
fn git_writes(word: &str) -> bool {
    let name = option_name(word);
    let abbreviation = name.len() > 2
        && name.starts_with("--")
        && !GIT_READING_PREFIXES.contains(&name)
        && WRITING_OPTIONS
            .iter()
            .any(|option| option.starts_with(name));
    abbreviation || bundles(word, 'O')
}

fn bundles(word: &str, letter: char) -> bool {
    word.strip_prefix('-').is_some_and(|bundle| {
        bundle
            .trim_start_matches(|other: char| other.is_ascii_alphanumeric() && other != letter)
            .starts_with(letter)
    })
}

fn option_name(word: &str) -> &str {
    word.split_once('=').map_or(word, |(name, _)| name)
}

fn jj_refusal(arguments: &[Word]) -> Option<Refusal> {
    let reads = subcommand(arguments, JJ_GLOBALS).is_some_and(|rest| {
        JJ_SUBCOMMANDS.iter().any(|path| {
            rest.len() >= path.len() && path.iter().zip(rest).all(|(name, word)| word.text == *name)
        })
    });
    // jj takes its global options after the subcommand too, and another repository's
    // configuration can run a program.
    let repository =
        |word: &Word| bundles(&word.text, 'R') || option_name(&word.text) == "--repository";
    if !reads || arguments.iter().any(repository) {
        return Some(Refusal::NotReading);
    }
    let options = arguments.iter().take_while(|word| word.text != "--");
    (!options
        .into_iter()
        .any(|word| word.text == "--ignore-working-copy"))
    .then_some(Refusal::Snapshot)
}

fn subcommand<'a>(arguments: &'a [Word], globals: &[Global]) -> Option<&'a [Word]> {
    let mut index = 0;
    while let Some(word) = arguments.get(index) {
        if !word.text.starts_with('-') {
            return Some(&arguments[index..]);
        }
        index += match word.text.split_once('=') {
            Some((name, _)) => globals
                .iter()
                .any(|global| matches!(global, Global::Valued(valued) if *valued == name))
                .then_some(1)?,
            None => match globals.iter().find(|global| global.name() == word.text)? {
                Global::Flag(_) => 1,
                Global::Valued(_) => 2,
            },
        };
    }
    None
}

impl Global {
    fn name(&self) -> &'static str {
        match self {
            Global::Flag(name) | Global::Valued(name) => name,
        }
    }
}
