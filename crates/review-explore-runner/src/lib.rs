use std::path::Path;

use review_explore::{ChangeAuthor, Comparison, TurnRequest};

mod decisions;
mod input;
mod rules;
mod unreviewed;

pub use decisions::EarlierDecisions;
pub use rules::TurnFile;
pub use unreviewed::Unreviewed;

#[derive(Debug, Default)]
pub struct RoundData {
    pub earlier: EarlierDecisions,
    pub notes: Option<String>,
}

pub const INDEX: &str = "index.md";

#[derive(Clone, Debug)]
pub struct TurnInstructions {
    instance: String,
    files: Vec<TurnFile>,
}

impl TurnInstructions {
    pub fn prepare(
        request: &TurnRequest,
        comparison: &Comparison,
        access: &str,
        unreviewed: &Unreviewed,
        round: &RoundData,
        answered: Option<review_types::QuestionNumber>,
    ) -> Self {
        let round = input::Round {
            repository_root: &comparison.repository_root,
            description: comparison.change_description(),
            decisions: &round.earlier,
            author: request.author,
            reviewer: request.reviewer.as_deref(),
            notes: round.notes.as_deref(),
        };
        let input = input::TurnInput {
            request,
            access,
            unreviewed,
            answered,
        };
        Self {
            instance: request.instance.clone(),
            files: rules::files(request, comparison, &input.to_string(), &round.to_string()),
        }
    }

    pub fn files(&self) -> &[TurnFile] {
        &self.files
    }

    pub fn prompt(&self, directory: &Path) -> String {
        format!(
            "Explore round {}: read {} and follow it. The turn ends in one \
             `reviewer-control submit-question` or `reviewer-control submit-conclusion` call.\n",
            self.instance,
            directory.join(INDEX).display(),
        )
    }
}

pub fn implementation_prompt(
    request: &review_explore::ImplementationRequest,
    author: ChangeAuthor,
) -> String {
    if author == ChangeAuthor::Other {
        return format!(
            "The reviewer clicked Post review on the Explore conclusion of someone else's change. Post the review below on the change's pull request, with the repository's usual tool for it, such as gh: each comment on the file and line it names, the others in the review's body. This action authorizes posting these comments only: do not edit code, push, approve or request changes. If you cannot find the change's pull request, say so and stop. Close with a short report that says what you posted and where.\n\nReview from the reviewer:\n{}",
            request.text
        );
    }
    format!(
        "The reviewer clicked Implement on the Explore conclusion. Implement the edited task list below in this conversation, following the repository instructions and validating the changes. This action authorizes code edits and tests for these tasks. Summary and future-work items are not additional implementation scope. Do not submit another review question or mark files reviewed as part of this action. Close with a short report for a reader who did not watch you work, has not seen your tool calls and has not read the code: first what changed for each task, then how you checked it and what is left, in plain full sentences using the repository's glossary (if any) or plain words and universal concepts, with no term you made up during the work and a code name only where the reader must find the code.\n\nTasks from the reviewer:\n{}",
        request.text
    )
}

#[cfg(test)]
mod tests;
