use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchemaKind {
    SubmitQuestion,
    ReviseQuestion,
    SubmitConclusion,
}

pub fn schema_for(kind: SchemaKind) -> Value {
    match kind {
        SchemaKind::SubmitQuestion => question_schema(),
        SchemaKind::ReviseQuestion => revision_schema(),
        SchemaKind::SubmitConclusion => conclusion_schema(),
    }
}

fn question_schema() -> Value {
    schemars::schema_for!(review_explore::InterviewUpdate).to_value()
}

fn revision_schema() -> Value {
    schemars::schema_for!(review_explore::QuestionRevision).to_value()
}

fn conclusion_schema() -> Value {
    schemars::schema_for!(review_explore::ConclusionSubmission).to_value()
}

#[cfg(test)]
#[path = "schema.tests.rs"]
mod tests;
