use serde_json::json;

use super::*;

fn fields_and_texts(texts: Vec<PageMarkdown<'_>>) -> Vec<(String, String)> {
    texts
        .into_iter()
        .map(|text| (text.field, text.text.into_owned()))
        .collect()
}

#[test]
fn an_update_s_page_markdown_is_every_text_the_page_draws_diagrams_in() {
    let update: InterviewUpdate = serde_json::from_value(json!({
        "instance": "round-1",
        "request": "req-1",
        "checkpoint": {"review_unit": "unit-1", "checkpoint": "cp-1"},
        "interpretation": {
            "answer": "a-1", "status": "accepted", "recap": "Recap.", "follow_ups": ["Plain."]
        },
        "reply": {"text": "Reply.", "evidence": []},
        "design": {
            "thesis": "Thesis.",
            "overview": {"thesis": "O.", "body": "Overview."},
            "data_flow": {"thesis": "D.", "body": "Data."},
            "algorithm": {"thesis": "A.", "body": "Algorithm."},
            "alternatives": {"thesis": "R.", "body": "Rejected."}
        },
        "topics": [],
        "next": {
            "id": "q", "version": 1, "topic": "t",
            "text": "Text?",
            "rationale": "Why.",
            "visual": "Sketch.",
            "alternatives": [
                {"id": "a", "text": "```mermaid\nnot drawn\n```", "outcome": "accepted"},
                {"id": "b", "text": "B", "outcome": "accepted"}
            ],
            "evidence": [],
            "assessments": {
                "door": "two_way",
                "reversibility": {
                    "summary": "Easy.", "details": "Revert.", "evidence": [], "unknowns": ["Traffic."]
                },
                "blast_radius": {"summary": "Small.", "evidence": [], "unknowns": []}
            }
        },
        "limitations": ["```mermaid\nnot drawn\n```"],
        "findings": []
    }))
    .unwrap();

    assert_eq!(
        fields_and_texts(update.page_markdown()),
        [
            ("interpretation.recap", "Recap."),
            ("reply.text", "Reply."),
            ("design.overview.body", "Overview."),
            ("design.data_flow.body", "Data."),
            ("design.algorithm.body", "Algorithm."),
            ("design.alternatives.body", "Rejected."),
            ("next.text", "Text?"),
            ("next.rationale and next.visual", "Why.\n\nSketch."),
            (
                "next.assessments.reversibility",
                "Revert.\n\nUnknown: Traffic."
            ),
            ("next.assessments.blast_radius", ""),
        ]
        .map(|(field, text)| (field.to_owned(), text.to_owned()))
    );
}

#[test]
fn a_conclusion_s_page_markdown_includes_the_draft_and_leaves_out_the_quiz() {
    let conclusion: ConclusionSubmission = serde_json::from_value(json!({
        "instance": "round-1",
        "request": "req-1",
        "checkpoint": {"review_unit": "unit-1", "checkpoint": "cp-1"},
        "interpretation": null,
        "summary": "Summary.",
        "to_be_implemented": "Draft.",
        "future_work": "Later.",
        "quiz_empty_reason": "```mermaid\nnot drawn\n```"
    }))
    .unwrap();

    assert_eq!(
        fields_and_texts(conclusion.page_markdown()),
        [
            ("summary", "Summary."),
            ("to_be_implemented", "Draft."),
            ("future_work", "Later."),
        ]
        .map(|(field, text)| (field.to_owned(), text.to_owned()))
    );
}
