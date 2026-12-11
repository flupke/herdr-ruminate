use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::{
    Assessments, ConclusionSubmission, Design, Exploration, Interpretation, InterviewUpdate,
    Question, QuestionRevision,
};

#[cfg(test)]
#[path = "diagram.tests.rs"]
mod tests;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct DiagramError {
    pub question: String,
    pub version: u32,
    pub source: String,
    pub message: String,
}

impl DiagramError {
    fn same_diagram(&self, other: &Self) -> bool {
        self.question == other.question
            && self.version == other.version
            && self.source == other.source
    }
}

impl Exploration {
    pub fn record_diagram_error(&mut self, error: DiagramError) -> eyre::Result<bool> {
        eyre::ensure!(
            self.posted(&error),
            "the round never posted version {} of question {}",
            error.version,
            error.question
        );
        match self
            .diagram_errors
            .iter_mut()
            .find(|kept| kept.same_diagram(&error))
        {
            Some(kept) if *kept == error => Ok(false),
            Some(kept) => {
                *kept = error;
                Ok(true)
            }
            None => {
                self.diagram_errors.push(error);
                Ok(true)
            }
        }
    }

    pub(crate) fn forget_diagram_errors_of_withdrawn_questions(&mut self) {
        let mut errors = std::mem::take(&mut self.diagram_errors);
        errors.retain(|error| self.posted(error));
        self.diagram_errors = errors;
    }

    fn posted(&self, error: &DiagramError) -> bool {
        self.questions
            .iter()
            .any(|question| question.is_version(&error.question, error.version))
    }
}

/// A text of a submission in which the Explore page draws each Diagram.
#[derive(Debug, Eq, PartialEq)]
pub struct PageMarkdown<'a> {
    /// The submission's field that holds the text, as the agent writes it, such as `next.text`.
    pub field: String,
    pub text: Cow<'a, str>,
}

impl<'a> PageMarkdown<'a> {
    fn of(field: impl Into<String>, text: &'a str) -> Self {
        Self {
            field: field.into(),
            text: Cow::Borrowed(text),
        }
    }
}

impl InterviewUpdate {
    pub fn page_markdown(&self) -> Vec<PageMarkdown<'_>> {
        let mut texts = recap(self.interpretation.as_ref());
        texts.extend(
            self.reply
                .iter()
                .map(|reply| PageMarkdown::of("reply.text", &reply.text)),
        );
        texts.extend(self.design.iter().flat_map(design_markdown));
        texts.extend(
            self.next
                .iter()
                .flat_map(|question| question_markdown(question, "next")),
        );
        texts
    }
}

impl QuestionRevision {
    pub fn page_markdown(&self) -> Vec<PageMarkdown<'_>> {
        question_markdown(&self.question, "question")
    }
}

impl ConclusionSubmission {
    pub fn page_markdown(&self) -> Vec<PageMarkdown<'_>> {
        let mut texts = recap(self.interpretation.as_ref());
        let conclusion = &self.conclusion;
        texts.extend([
            PageMarkdown::of("summary", &conclusion.summary),
            PageMarkdown::of("to_be_implemented", &conclusion.to_be_implemented),
            PageMarkdown::of("future_work", &conclusion.future_work),
        ]);
        texts
    }
}

fn recap(interpretation: Option<&Interpretation>) -> Vec<PageMarkdown<'_>> {
    interpretation
        .map(|interpretation| PageMarkdown::of("interpretation.recap", &interpretation.recap))
        .into_iter()
        .collect()
}

fn design_markdown(design: &Design) -> Vec<PageMarkdown<'_>> {
    let fields = ["overview", "data_flow", "algorithm", "alternatives"];
    fields
        .into_iter()
        .zip(design.parts())
        .map(|(field, part)| PageMarkdown {
            field: format!("design.{field}.body"),
            text: part.body,
        })
        .collect()
}

fn question_markdown<'a>(question: &'a Question, at: &str) -> Vec<PageMarkdown<'a>> {
    let mut texts = vec![
        PageMarkdown::of(format!("{at}.text"), &question.text),
        PageMarkdown {
            field: format!("{at}.rationale and {at}.visual"),
            text: Cow::Owned(question.context()),
        },
    ];
    let fields = ["reversibility", "blast_radius"];
    for (field, section) in fields
        .into_iter()
        .zip(question.assessments.iter().flat_map(Assessments::sections))
    {
        texts.push(PageMarkdown {
            field: format!("{at}.assessments.{field}"),
            text: Cow::Owned(section.details),
        });
    }
    texts
}
