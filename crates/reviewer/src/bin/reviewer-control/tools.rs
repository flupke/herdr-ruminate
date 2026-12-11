use std::env;
use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

use review_api::{Endpoint, SchemaKind, WireOperation, WireRequest};
use review_repository::repository::Repository;
use review_threads::{MessageId, ThreadId};

use super::{diagrams, help};

const CODEX_SESSION_ENV: &str = "CODEX_THREAD_ID";
const ANTIGRAVITY_SESSION_ENV: &str = "ANTIGRAVITY_CONVERSATION_ID";

pub(super) fn dispatch(command: &str, args: &[String]) -> Option<eyre::Result<()>> {
    match command {
        "list-threads" => Some(list_threads(args.to_vec())),
        "get-thread" => Some(get_thread(args.to_vec())),
        "get-new-messages" => Some(get_new_messages(args.to_vec())),
        "reply" => Some(reply(args.to_vec())),
        "submit-question" => Some(submit_json(
            args.to_vec(),
            command,
            help::SUBMIT_QUESTION,
            SchemaKind::SubmitQuestion,
        )),
        "revise-question" => Some(submit_json(
            args.to_vec(),
            command,
            help::REVISE_QUESTION,
            SchemaKind::ReviseQuestion,
        )),
        "submit-conclusion" => Some(submit_json(
            args.to_vec(),
            command,
            help::SUBMIT_CONCLUSION,
            SchemaKind::SubmitConclusion,
        )),
        _ => None,
    }
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> eyre::Result<String> {
    args.next()
        .ok_or_else(|| eyre::eyre!("{flag} requires a value"))
}

fn parse_port(value: &str) -> eyre::Result<u16> {
    let port: u16 = value
        .parse()
        .map_err(|_| eyre::eyre!("--port must be a port number, got `{value}`"))?;
    if port == 0 {
        eyre::bail!("--port must be nonzero");
    }
    Ok(port)
}

fn resolve_endpoint(port: Option<u16>) -> eyre::Result<Endpoint> {
    let cwd = env::current_dir()?;
    let endpoint = if let Some(port) = port {
        Endpoint::for_repository(&cwd, Some(port))
    } else if env::var_os(review_api::PORT_ENV).is_some() {
        Endpoint::from_env(&cwd)
    } else {
        Repository::discover(&cwd)
            .map_err(|error| format!("Cannot locate the reviewer repository: {error}"))
            .and_then(|repository| Endpoint::for_repository(repository.root(), None))
    };
    endpoint.map_err(eyre::Report::msg)
}

fn agent_session() -> Option<String> {
    [CODEX_SESSION_ENV, ANTIGRAVITY_SESSION_ENV]
        .into_iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
}

fn invoke(port: Option<u16>, access: String, operation: WireOperation) -> eyre::Result<()> {
    diagrams::check(&operation)?;
    let endpoint = resolve_endpoint(port)?;
    let request = WireRequest {
        access,
        agent_session: agent_session(),
        operation,
    };
    let result = review_api::call(endpoint, &request).map_err(eyre::Report::msg)?;
    println!("{result}");
    Ok(())
}

fn require_review(review: Option<String>, command: &str) -> eyre::Result<String> {
    review.ok_or_else(|| {
        eyre::eyre!("--review <access> is required; run `reviewer-control {command} --help`")
    })
}

fn parse_review_only(
    args: Vec<String>,
    command: &str,
) -> eyre::Result<Option<(String, Option<u16>)>> {
    let (mut review, mut port) = (None, None);
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--review" => review = Some(next_value(&mut iter, "--review")?),
            "--port" => port = Some(parse_port(&next_value(&mut iter, "--port")?)?),
            other => {
                eyre::bail!(
                    "unexpected argument `{other}`; run `reviewer-control {command} --help`"
                );
            }
        }
    }
    Ok(Some((require_review(review, command)?, port)))
}

fn list_threads(args: Vec<String>) -> eyre::Result<()> {
    let Some((review, port)) = parse_review_only(args, "list-threads")? else {
        print!("{}", help::LIST_THREADS);
        return Ok(());
    };
    invoke(port, review, WireOperation::ListThreads)
}

fn get_new_messages(args: Vec<String>) -> eyre::Result<()> {
    let Some((review, port)) = parse_review_only(args, "get-new-messages")? else {
        print!("{}", help::GET_NEW_MESSAGES);
        return Ok(());
    };
    invoke(port, review, WireOperation::GetNewMessages)
}

fn parse_get_thread(args: Vec<String>) -> eyre::Result<Option<(String, String, Option<u16>)>> {
    let (mut review, mut thread_id, mut port) = (None, None, None);
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--review" => review = Some(next_value(&mut iter, "--review")?),
            "--thread-id" => thread_id = Some(next_value(&mut iter, "--thread-id")?),
            "--port" => port = Some(parse_port(&next_value(&mut iter, "--port")?)?),
            other if !other.starts_with('-') && thread_id.is_none() => {
                thread_id = Some(other.to_owned());
            }
            other => {
                eyre::bail!(
                    "unexpected argument `{other}`; run `reviewer-control get-thread --help`"
                );
            }
        }
    }
    let review = require_review(review, "get-thread")?;
    let thread_id = thread_id.ok_or_else(|| {
        eyre::eyre!("<thread-id> is required; run `reviewer-control get-thread --help`")
    })?;
    Ok(Some((review, thread_id, port)))
}

fn get_thread(args: Vec<String>) -> eyre::Result<()> {
    let Some((review, thread_id, port)) = parse_get_thread(args)? else {
        print!("{}", help::GET_THREAD);
        return Ok(());
    };
    invoke(
        port,
        review,
        WireOperation::GetThread {
            thread_id: ThreadId::from(thread_id),
        },
    )
}

#[derive(Default)]
struct ReplyArgs {
    review: Option<String>,
    thread_id: Option<String>,
    in_reply_to: Option<String>,
    message_id: Option<String>,
    text: Option<TextSource>,
    port: Option<u16>,
}

enum TextSource {
    Inline(String),
    File(PathBuf),
    Stdin,
}

impl TextSource {
    fn read(self) -> eyre::Result<String> {
        match self {
            Self::Inline(text) => Ok(text),
            Self::File(path) if path.as_os_str() == "-" => read_stdin(),
            Self::File(path) => Ok(fs::read_to_string(path)?),
            Self::Stdin => read_stdin(),
        }
    }
}

fn set_source(
    slot: &mut Option<TextSource>,
    source: TextSource,
    conflict_hint: &str,
) -> eyre::Result<()> {
    if slot.is_some() {
        eyre::bail!("specify only one of {conflict_hint}");
    }
    *slot = Some(source);
    Ok(())
}

fn parse_reply_text_flag(
    arg: &str,
    iter: &mut impl Iterator<Item = String>,
    slot: &mut Option<TextSource>,
) -> eyre::Result<bool> {
    let hint = "--text, --text-file, or --stdin";
    match arg {
        "--text" => set_source(slot, TextSource::Inline(next_value(iter, "--text")?), hint)?,
        "--text-file" => set_source(
            slot,
            TextSource::File(next_value(iter, "--text-file")?.into()),
            hint,
        )?,
        "--stdin" => set_source(slot, TextSource::Stdin, hint)?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_reply(args: Vec<String>) -> eyre::Result<Option<ReplyArgs>> {
    let mut parsed = ReplyArgs::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if parse_reply_text_flag(&arg, &mut iter, &mut parsed.text)? {
            continue;
        }
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--review" => parsed.review = Some(next_value(&mut iter, "--review")?),
            "--thread-id" => parsed.thread_id = Some(next_value(&mut iter, "--thread-id")?),
            "--in-reply-to" => parsed.in_reply_to = Some(next_value(&mut iter, "--in-reply-to")?),
            "--message-id" => parsed.message_id = Some(next_value(&mut iter, "--message-id")?),
            "--port" => parsed.port = Some(parse_port(&next_value(&mut iter, "--port")?)?),
            other => {
                eyre::bail!("unexpected argument `{other}`; run `reviewer-control reply --help`");
            }
        }
    }
    Ok(Some(parsed))
}

fn reply(args: Vec<String>) -> eyre::Result<()> {
    let Some(parsed) = parse_reply(args)? else {
        print!("{}", help::REPLY);
        return Ok(());
    };
    let review = require_review(parsed.review, "reply")?;
    let missing =
        |flag: &str| eyre::eyre!("{flag} is required; run `reviewer-control reply --help`");
    let thread_id = parsed.thread_id.ok_or_else(|| missing("--thread-id"))?;
    let in_reply_to = parsed.in_reply_to.ok_or_else(|| missing("--in-reply-to"))?;
    let message_id = parsed.message_id.ok_or_else(|| missing("--message-id"))?;
    let text = parsed
        .text
        .ok_or_else(|| missing("--text, --text-file, or --stdin"))?
        .read()?;
    let in_reply_to =
        MessageId::parse(&in_reply_to).map_err(|_| eyre::eyre!("--in-reply-to must be a UUID"))?;
    invoke(
        parsed.port,
        review,
        WireOperation::Reply {
            thread_id: ThreadId::from(thread_id),
            message_id,
            text,
            in_reply_to,
        },
    )
}

#[derive(Default)]
struct JsonSubmitArgs {
    review: Option<String>,
    payload: Option<TextSource>,
    port: Option<u16>,
    schema: bool,
}

fn parse_json_submit(args: Vec<String>, command: &str) -> eyre::Result<Option<JsonSubmitArgs>> {
    let mut parsed = JsonSubmitArgs::default();
    let mut iter = args.into_iter();
    let hint = "--file or --json";
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--review" => parsed.review = Some(next_value(&mut iter, "--review")?),
            "--file" => set_source(
                &mut parsed.payload,
                TextSource::File(next_value(&mut iter, "--file")?.into()),
                hint,
            )?,
            "--json" => set_source(
                &mut parsed.payload,
                TextSource::Inline(next_value(&mut iter, "--json")?),
                hint,
            )?,
            "--port" => parsed.port = Some(parse_port(&next_value(&mut iter, "--port")?)?),
            "--schema" => parsed.schema = true,
            other => {
                eyre::bail!(
                    "unexpected argument `{other}`; run `reviewer-control {command} --help`"
                );
            }
        }
    }
    Ok(Some(parsed))
}

fn submit_json(
    args: Vec<String>,
    command: &str,
    help_text: &str,
    kind: SchemaKind,
) -> eyre::Result<()> {
    let Some(parsed) = parse_json_submit(args, command)? else {
        print!("{help_text}");
        return Ok(());
    };
    if parsed.schema {
        println!(
            "{}",
            serde_json::to_string_pretty(&review_api::schema_for(kind))?
        );
        return Ok(());
    }
    let review = require_review(parsed.review, command)?;
    let raw = parsed.payload.unwrap_or(TextSource::Stdin).read()?;
    let operation = match kind {
        SchemaKind::SubmitQuestion => WireOperation::SubmitQuestion {
            update: Box::new(
                serde_json::from_str(&raw).map_err(|error| invalid_json(command, &error))?,
            ),
        },
        SchemaKind::ReviseQuestion => WireOperation::ReviseQuestion {
            revision: Box::new(
                serde_json::from_str(&raw).map_err(|error| invalid_json(command, &error))?,
            ),
        },
        SchemaKind::SubmitConclusion => {
            let mut conclusion: review_explore::ConclusionSubmission =
                serde_json::from_str(&raw).map_err(|error| invalid_json(command, &error))?;
            conclusion.review.clone_from(&review);
            WireOperation::SubmitConclusion {
                conclusion: Box::new(conclusion),
            }
        }
    };
    invoke(parsed.port, review, operation)
}

fn invalid_json(command: &str, error: &serde_json::Error) -> eyre::Report {
    eyre::eyre!(
        "Invalid JSON payload for {command}: {error}\n\
         Run `reviewer-control {command} --schema` to inspect the expected JSON schema."
    )
}

fn read_stdin() -> eyre::Result<String> {
    let mut buffer = String::new();
    std::io::stdin().read_to_string(&mut buffer)?;
    Ok(buffer)
}
