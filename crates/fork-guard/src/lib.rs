use commands::Refusal;
use shell::ShellError;

mod commands;
mod sed;
mod shell;

pub fn command_refusal(command: &str) -> Option<String> {
    if let Some(header) = strip_quoted_heredoc(command) {
        return heredoc_refusal(command, header);
    }
    let pipe = match shell::split_pipe(command) {
        Ok(pipe) => pipe,
        Err(error) => return Some(shell_refusal(command, &error)),
    };
    if pipe.len() == 1 && commands::is_reviewer_allowed(&pipe[0]) {
        return None;
    }
    let refusal = pipe.iter().find_map(|words| commands::refusal(words))?;
    Some(format_refusal(command, refusal))
}

fn heredoc_refusal(command: &str, header: &str) -> Option<String> {
    match shell::split_pipe(header) {
        Ok(pipe) if pipe.len() == 1 && commands::is_reviewer_submit_subcommand(&pipe[0]) => None,
        Ok(_) => Some(format!(
            "`{command}` is not allowed: a heredoc is allowed only with \
             `reviewer-control submit-question` or `reviewer-control submit-conclusion`."
        )),
        Err(error) => Some(shell_refusal(command, &error)),
    }
}

fn format_refusal(command: &str, refusal: Refusal) -> String {
    match refusal {
        Refusal::NotReading => format!(
            "`{command}` is not allowed: this session only reads code (jj and git log, diff, \
             show; jj file show and list; rg; cat; sed -n with p; ls and the like) or runs \
             `reviewer-control submit-question`, `reviewer-control submit-conclusion`, or \
             `reviewer-control agents`."
        ),
        Refusal::Snapshot => format!(
            "`{command}` is not allowed: run jj with --ignore-working-copy, as in \
             `jj --ignore-working-copy log`, so that it records no operation."
        ),
    }
}

pub fn is_submit_command(command: &str) -> bool {
    let header = strip_quoted_heredoc(command).unwrap_or(command);
    shell::split_pipe(header)
        .is_ok_and(|pipe| pipe.len() == 1 && commands::is_reviewer_submit_invocation(&pipe[0]))
}

// Single-quoted heredoc (`<<'DELIM'\n...\nDELIM`) feeds literal stdin with no shell expansion.
fn strip_quoted_heredoc(command: &str) -> Option<&str> {
    let (header, rest) = command.split_once('\n')?;
    let (prefix, delimiter) = parse_heredoc_header(header.trim_end_matches('\r'))?;
    if !heredoc_body_closes_at_end(rest, delimiter) {
        return None;
    }
    Some(prefix)
}

fn parse_heredoc_header(header: &str) -> Option<(&str, &str)> {
    let trimmed = header.trim_end_matches([' ', '\t']);
    let without_close = trimmed.strip_suffix('\'')?;
    let (before_open, delimiter) = without_close.rsplit_once('\'')?;
    if delimiter.is_empty()
        || !delimiter
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        return None;
    }
    let prefix = before_open
        .trim_end_matches([' ', '\t'])
        .strip_suffix("<<")?;
    Some((prefix, delimiter))
}

fn heredoc_body_closes_at_end(rest: &str, delimiter: &str) -> bool {
    let body = rest.strip_suffix('\n').unwrap_or(rest);
    let mut lines = body.split('\n').map(|line| line.trim_end_matches('\r'));
    let Some(last) = lines.next_back() else {
        return false;
    };
    last == delimiter && !lines.any(|line| line == delimiter)
}

fn shell_refusal(command: &str, error: &ShellError) -> String {
    let reason = match error {
        ShellError::Form('`') => "a backtick outside single quotes".to_owned(),
        ShellError::Form('$') => "`$` outside single quotes".to_owned(),
        ShellError::Form(form) => format!("`{form}` outside quotes"),
        ShellError::LeadingGlob(glob) => {
            format!("`{glob}` outside quotes at the start of a word or in an option")
        }
        ShellError::Control => "a newline or another control character".to_owned(),
        ShellError::Unclosed => "an unclosed quote".to_owned(),
        ShellError::Empty => "an empty command".to_owned(),
    };
    format!(
        "`{command}` is not allowed: it holds {reason}. This session runs one reading command \
         or a pipe, or `reviewer-control submit-question`/`submit-conclusion` (with optional \
         `<<'EOF'` heredoc), with no list, substitution or redirection but 2>/dev/null and 2>&1; \
         quote a pattern that holds one of these characters."
    )
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
