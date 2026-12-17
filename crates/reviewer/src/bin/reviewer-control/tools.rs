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

#[derive(clap::Subcommand)]
pub(super) enum ThreadCommand {
    #[command(about = "List posted review threads", long_about = help::LIST_THREADS, after_long_help = help::LIST_THREADS_EXAMPLE)]
    ListThreads(ReviewArgs),
    #[command(about = "Read a thread and its code context", long_about = help::GET_THREAD, after_long_help = help::GET_THREAD_EXAMPLE)]
    #[command(group = clap::ArgGroup::new("thread").required(true).args(["id", "thread_id"]))]
    GetThread {
        #[command(flatten)]
        review: ReviewArgs,
        #[arg(value_name = "THREAD_ID", help = "Thread to read")]
        id: Option<String>,
        #[arg(long, help = "Thread to read instead of the positional ID")]
        thread_id: Option<String>,
    },
    #[command(about = "Fetch pending reviewer comments and instructions", long_about = help::GET_NEW_MESSAGES, after_long_help = help::GET_NEW_MESSAGES_EXAMPLE)]
    GetNewMessages(ReviewArgs),
    #[command(about = "Post an agent reply and acknowledge comments", long_about = help::REPLY, after_long_help = help::REPLY_EXAMPLE)]
    Reply {
        #[command(flatten)]
        review: ReviewArgs,
        #[arg(long, help = "Thread to reply to")]
        thread_id: String,
        #[arg(long, value_name = "UUID", value_parser = |id: &str| MessageId::parse(id).map_err(|_| "expected a UUID"), help = "Copy in_reply_to from the fetched thread")]
        in_reply_to: MessageId,
        #[arg(
            long,
            value_name = "UUID",
            help = "Fresh ID for this reply, reused unchanged on retry"
        )]
        message_id: String,
        #[command(flatten)]
        source: ReplySource,
    },
}

#[derive(clap::Args)]
pub(super) struct ReviewArgs {
    #[arg(
        long = "review",
        value_name = "ACCESS",
        help = "Review access value supplied by the reviewer"
    )]
    access: String,
    #[command(flatten)]
    endpoint: EndpointOptions,
}

#[derive(clap::Args)]
struct EndpointOptions {
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..), help = "Override the localhost port (or set HERDR_REVIEWER_PORT)")]
    port: Option<u16>,
}

#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub(super) struct ReplySource {
    #[arg(long, allow_hyphen_values = true, help = "Reply text")]
    text: Option<String>,
    #[arg(
        long,
        allow_hyphen_values = true,
        value_name = "PATH",
        help = "Read the reply from a file (- for stdin)"
    )]
    text_file: Option<PathBuf>,
    #[arg(long, help = "Read the reply from standard input")]
    stdin: bool,
}

#[derive(clap::Subcommand)]
pub(super) enum Explore {
    #[command(about = "Submit the next Explore question", long_about = help::SUBMIT_QUESTION, after_long_help = help::SUBMIT_QUESTION_EXAMPLE)]
    SubmitQuestion(Submission),
    #[command(about = "Replace the open Explore question", long_about = help::REVISE_QUESTION, after_long_help = help::REVISE_QUESTION_EXAMPLE)]
    ReviseQuestion(Submission),
    #[command(about = "Conclude the Explore round", long_about = help::SUBMIT_CONCLUSION, after_long_help = help::SUBMIT_CONCLUSION_EXAMPLE)]
    SubmitConclusion(Submission),
}

#[derive(clap::Args)]
#[command(group = clap::ArgGroup::new("action").required(true).multiple(true).args(["review", "schema"]))]
pub(super) struct Submission {
    #[arg(
        long,
        value_name = "ACCESS",
        help = "Explore review access value from the latest turn.md"
    )]
    review: Option<String>,
    #[arg(
        long,
        conflicts_with = "json",
        allow_hyphen_values = true,
        value_name = "PATH",
        help = "Read JSON from a file (- for stdin, the default)"
    )]
    file: Option<PathBuf>,
    #[arg(long, help = "Pass the JSON payload inline")]
    json: Option<String>,
    #[arg(long, help = "Print the full JSON Schema for the payload and exit")]
    schema: bool,
    #[command(flatten)]
    endpoint: EndpointOptions,
}

impl ThreadCommand {
    pub(super) fn run(self) -> eyre::Result<()> {
        let (review, operation) = match self {
            Self::ListThreads(review) => (review, WireOperation::ListThreads),
            Self::GetNewMessages(review) => (review, WireOperation::GetNewMessages),
            Self::GetThread {
                review,
                id,
                thread_id,
            } => (
                review,
                WireOperation::GetThread {
                    thread_id: ThreadId::from(id.or(thread_id).expect("required thread ID")),
                },
            ),
            Self::Reply {
                review,
                thread_id,
                in_reply_to,
                message_id,
                source,
            } => (
                review,
                WireOperation::Reply {
                    thread_id: ThreadId::from(thread_id),
                    in_reply_to,
                    message_id,
                    text: read_input(source.text, source.text_file)?,
                },
            ),
        };
        invoke(review.endpoint.port, review.access, operation)
    }
}

fn read_input(inline: Option<String>, file: Option<PathBuf>) -> eyre::Result<String> {
    if let Some(text) = inline {
        return Ok(text);
    }
    if let Some(path) = file.filter(|path| path.as_os_str() != "-") {
        return Ok(fs::read_to_string(path)?);
    }
    let mut buffer = String::new();
    std::io::stdin().read_to_string(&mut buffer)?;
    Ok(buffer)
}

impl Explore {
    pub(super) fn run(self, command: &str) -> eyre::Result<()> {
        match self {
            Self::SubmitQuestion(args) => {
                args.run(command, SchemaKind::SubmitQuestion, |raw, _| {
                    Ok(WireOperation::SubmitQuestion {
                        update: serde_json::from_str(raw)?,
                    })
                })
            }
            Self::ReviseQuestion(args) => {
                args.run(command, SchemaKind::ReviseQuestion, |raw, _| {
                    Ok(WireOperation::ReviseQuestion {
                        revision: serde_json::from_str(raw)?,
                    })
                })
            }
            Self::SubmitConclusion(args) => {
                args.run(command, SchemaKind::SubmitConclusion, |raw, review| {
                    let mut conclusion: Box<review_explore::ConclusionSubmission> =
                        serde_json::from_str(raw)?;
                    review.clone_into(&mut conclusion.review);
                    Ok(WireOperation::SubmitConclusion { conclusion })
                })
            }
        }
    }
}

impl Submission {
    fn run(
        self,
        command: &str,
        kind: SchemaKind,
        parse: impl FnOnce(&str, &str) -> serde_json::Result<WireOperation>,
    ) -> eyre::Result<()> {
        if self.schema {
            println!(
                "{}",
                serde_json::to_string_pretty(&review_api::schema_for(kind))?
            );
            return Ok(());
        }
        let review = self.review.expect("review required for submission");
        let raw = read_input(self.json, self.file)?;
        let operation = parse(&raw, &review).map_err(|error| invalid_json(command, &error))?;
        invoke(self.endpoint.port, review, operation)
    }
}

fn invalid_json(command: &str, error: &serde_json::Error) -> eyre::Report {
    eyre::eyre!(
        "Invalid JSON payload for {command}: {error}\n\
         Run `reviewer-control {command} --schema` to inspect the expected JSON schema."
    )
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
