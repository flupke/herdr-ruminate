use review_threads::{MessageId, Post, ReviewThread, ThreadId, ThreadSubject};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Operation, Response};

const MAX_EXPLORE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize, Serialize)]
pub struct WireRequest {
    pub access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<String>,
    #[serde(flatten)]
    pub operation: WireOperation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum WireOperation {
    ListThreads,
    GetThread {
        thread_id: ThreadId,
    },
    GetNewMessages,
    Reply {
        thread_id: ThreadId,
        message_id: String,
        text: String,
        in_reply_to: MessageId,
    },
    SubmitQuestion {
        update: Box<review_explore::InterviewUpdate>,
    },
    SubmitConclusion {
        conclusion: Box<review_explore::ConclusionSubmission>,
    },
    ReviseQuestion {
        revision: Box<review_explore::QuestionRevision>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireResponse {
    Ok(Value),
    Error(String),
}

impl WireOperation {
    pub(crate) fn into_operation(self) -> Result<Operation, String> {
        match self {
            Self::ListThreads => Ok(Operation::ListThreads),
            Self::GetThread { thread_id } => Ok(Operation::GetThread(thread_id)),
            Self::GetNewMessages => Ok(Operation::GetNewMessages),
            Self::Reply {
                thread_id,
                message_id,
                text,
                in_reply_to,
            } => {
                let message_id = MessageId::parse(&message_id)?;
                Ok(Operation::Reply(Box::new(Post::answer(
                    thread_id,
                    message_id,
                    text,
                    in_reply_to,
                ))))
            }
            Self::SubmitQuestion { update } => {
                check_size(&update)?;
                Ok(Operation::SubmitQuestion(update))
            }
            Self::SubmitConclusion { conclusion } => {
                check_size(&conclusion)?;
                Ok(Operation::SubmitConclusion(conclusion))
            }
            Self::ReviseQuestion { revision } => {
                check_size(&revision)?;
                Ok(Operation::ReviseQuestion(revision))
            }
        }
    }
}

fn check_size(input: &impl Serialize) -> Result<(), String> {
    if serde_json::to_vec(input)
        .map_err(|error| error.to_string())?
        .len()
        > MAX_EXPLORE_BYTES
    {
        return Err("Explore response exceeds 1 MiB; submit concise output".into());
    }
    Ok(())
}

pub(crate) fn format_response(response: Response) -> Value {
    match response {
        Response::Posted(id) => json!({"message_id": id}),
        Response::Explore { applied, shown_as } => {
            let mut result = json!({"accepted": true, "applied": applied});
            if let Some(number) = shown_as {
                result["shown_as"] = json!(number.to_string());
            }
            result
        }
        Response::Threads(threads) => {
            json!({"threads": threads.iter().map(format_thread).collect::<Vec<_>>()})
        }
        Response::NewMessages(threads) => json!({
            "instructions": crate::instructions::for_threads(&threads),
            "threads": threads.iter().map(format_thread).collect::<Vec<_>>(),
        }),
    }
}

fn format_thread(thread: &ReviewThread) -> Value {
    let in_reply_to = thread.last_comment().map(|message| &message.id);
    match &thread.subject {
        ThreadSubject::Code(source) => {
            let anchor = &source.anchor;
            let mut thread = json!({
                "thread_id": thread.id,
                "path": thread.path(),
                "in_reply_to": in_reply_to,
                "source_checkpoint": anchor.source_checkpoint,
                "old_path": anchor.old_path,
                "new_path": anchor.new_path,
                "old_lines": anchor.old_lines,
                "new_lines": anchor.new_lines,
                "code_context": source.excerpt,
                "messages": thread.messages,
            });
            if let Some(group) = &source.group {
                thread["commits"] = json!(group.commits);
                thread["written_by"] = json!(group.written_by);
            }
            thread
        }
        ThreadSubject::Round { round } => json!({
            "thread_id": thread.id,
            "explore_round": round,
            "in_reply_to": in_reply_to,
            "messages": thread.messages,
        }),
    }
}
