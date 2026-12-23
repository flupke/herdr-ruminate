use serde_json::json;

use super::{conclusion_schema, question_schema, revision_schema};
use crate::Response;
use crate::wire::format_response;

fn explore_result(shown_as: Option<usize>) -> serde_json::Value {
    format_response(Response::Explore {
        applied: false,
        shown_as: shown_as.map(Into::into),
    })
}

#[test]
fn a_conclusion_result_says_only_whether_the_turn_was_new() {
    assert_eq!(
        explore_result(None),
        json!({"accepted": true, "applied": false})
    );
}

#[test]
fn a_question_result_gives_the_number_the_reviewer_sees() {
    assert_eq!(
        explore_result(Some(3)),
        json!({"accepted": true, "applied": false, "shown_as": "Q3"})
    );
}

#[test]
fn a_round_conversation_names_its_round_and_each_message_its_question_and_quote() {
    let mut book = review_threads::ReviewThreads::new("change".into());
    book.post(review_threads::Post::to_round(
        "round-1",
        "Why a lock?".into(),
        Some(review_threads::AskedUnder::Question {
            question: "q-lock".into(),
            version: 2,
            number: None,
        }),
        Some("the store takes a lock".into()),
    ))
    .unwrap();
    let thread = book.round_conversation("round-1").unwrap().clone();
    let value = format_response(Response::Threads(vec![thread.clone()]));

    let fetched = &value["threads"][0];
    assert_eq!(fetched["thread_id"], json!(thread.id));
    assert_eq!(fetched["explore_round"], "round-1");
    assert_eq!(fetched["in_reply_to"], json!(thread.messages[0].id));
    assert_eq!(fetched.get("code_context"), None);
    let message = &fetched["messages"][0];
    assert_eq!(
        message["asked_under"],
        json!({"stage": "question", "question": "q-lock", "version": 2})
    );
    assert_eq!(message["quote"], "the store takes a lock");
}

fn instructions(threads: Vec<review_threads::ReviewThread>) -> String {
    let value = format_response(Response::NewMessages(threads));
    value["instructions"].as_str().unwrap().to_owned()
}

fn code_anchor() -> review_source::DiffRangeAnchor {
    review_source::DiffRangeAnchor {
        source_checkpoint: "initial".into(),
        old_path: None,
        new_path: Some("lib.rs".into()),
        old_lines: None,
        new_lines: Some(0..1),
        target_kind: review_source::AnchorKind::Lines,
        source_hunk_count: 1,
        old_content: None,
        new_content: Some(b"original\n".to_vec()),
        diff_hash: "hash".into(),
    }
}

#[test]
fn new_messages_bring_the_rules_of_a_round_conversation_only_with_one() {
    let mut book = review_threads::ReviewThreads::new("change".into());
    book.post(review_threads::Post::start(
        code_anchor(),
        "+original".into(),
        "Rename this".into(),
    ))
    .unwrap();
    book.post(review_threads::Post::to_round(
        "round-1",
        "Why a lock?".into(),
        None,
        None,
    ))
    .unwrap();
    let [code, round] = [0, 1].map(|index| book.threads()[index].clone());

    let on_code = instructions(vec![code.clone()]);
    assert!(!on_code.contains("revise-question"), "{on_code}");
    assert!(on_code.contains("reviewer-control reply"), "{on_code}");
    let with_round = instructions(vec![code, round]);
    assert!(with_round.starts_with(&on_code), "{with_round}");
    assert!(
        with_round.contains("reviewer-control revise-question"),
        "{with_round}"
    );
    assert_ne!(
        instructions(Vec::new()),
        on_code,
        "nothing to answer, nothing to reply to"
    );
}

#[test]
fn a_comment_on_a_group_names_its_commits_and_the_one_that_wrote_the_lines() {
    let commit = |change: &str, title: &str| review_threads::CommentedCommit {
        change_id: change.into(),
        title: title.into(),
    };
    let thread = |group| {
        let mut book = review_threads::ReviewThreads::new("second".into());
        let source = review_threads::ThreadSource {
            anchor: code_anchor(),
            excerpt: "+original".into(),
            group,
        };
        let mut draft = review_threads::Draft::start("lib.rs".into(), source.into());
        draft.text = "Rename this".into();
        book.post(draft.post()).unwrap();
        book.threads()[0].clone()
    };
    let on_group = thread(Some(review_threads::CommentedGroup {
        commits: vec![commit("first", "Add"), commit("second", "Use")],
        written_by: Some(commit("first", "Add")),
    }));
    let alone = thread(None);

    let value = format_response(Response::NewMessages(vec![on_group.clone()]));
    let shown = &value["threads"][0];
    assert_eq!(
        shown["written_by"],
        json!({"change_id": "first", "title": "Add"})
    );
    assert_eq!(shown["commits"][1]["change_id"], "second");
    assert!(instructions(vec![on_group]).contains("written_by"));

    let value = format_response(Response::NewMessages(vec![alone.clone()]));
    assert_eq!(value["threads"][0].get("commits"), None);
    assert!(!instructions(vec![alone]).contains("written_by"));
}

#[test]
fn explore_question_schema_describes_the_full_submission() {
    let schema = question_schema();
    let definitions = &schema["$defs"];
    for name in [
        "Alternative",
        "Topic",
        "AgendaChange",
        "Reply",
        "Design",
        "DesignPart",
        "Interpretation",
        "Assessments",
        "Consequence",
        "EvidenceRef",
        "CodeLocation",
        "ReviewCheckpoint",
        "SourceLineRange",
    ] {
        assert_eq!(definitions[name]["type"], "object", "{name}");
        assert!(
            !definitions[name]["properties"]
                .as_object()
                .unwrap()
                .is_empty(),
            "{name}"
        );
    }
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("next"))
    );
    assert_eq!(schema["properties"]["next"]["type"], "object");
    for marks in ["reviewed", "reopened"] {
        assert_eq!(
            schema["properties"][marks]["items"]["$ref"],
            "#/$defs/CodeLocation"
        );
    }
    assert!(schema["properties"].get("inspections").is_none());
    assert!(schema["properties"].get("conclusion").is_none());
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["properties"]["glossary"]["type"], "object");
    assert_eq!(
        schema["properties"]["glossary"]["additionalProperties"]["type"],
        "string"
    );
    assert!(definitions["Topic"]["properties"].get("status").is_none());
    let question = &schema["properties"]["next"]["properties"];
    assert_eq!(question["alternatives"]["minItems"], 2);
    assert_eq!(question["alternatives"]["maxItems"], 5);
    assert_eq!(question["evidence"]["items"]["$ref"], "#/$defs/EvidenceRef");
    assert_eq!(
        definitions["EvidenceRef"]["properties"]["notes"]["type"],
        "string"
    );
    assert_eq!(
        definitions["TopicStatus"]["enum"],
        json!(["open", "accepted", "needs_follow_up"])
    );
    assert_eq!(definitions["SourceSide"]["enum"], json!(["old", "new"]));
    assert_eq!(definitions["ReviewUnit"]["type"], "string");
    let paths = definitions["PathInput"]["anyOf"].as_array().unwrap();
    assert!(paths.iter().any(|path| path["type"] == "string"));
    assert!(
        paths
            .iter()
            .any(|path| path["type"] == "array" && path["items"]["type"] == "integer")
    );
}

#[test]
fn the_conclusion_schema_takes_its_sections_and_marks_without_review_in_json() {
    let schema = conclusion_schema();
    assert!(
        schema["properties"].get("review").is_none(),
        "access comes from --review, not JSON: {}",
        schema["properties"]
    );
    assert_eq!(
        schema["properties"]["checkpoint"]["$ref"],
        "#/$defs/ReviewCheckpoint"
    );
    assert_eq!(
        schema["$defs"]["ReviewCheckpoint"]["properties"]["checkpoint"]["type"],
        "string"
    );
    let interpretation = schema["properties"]["interpretation"]["anyOf"]
        .as_array()
        .unwrap();
    assert!(
        interpretation
            .iter()
            .any(|shape| shape["$ref"] == "#/$defs/Interpretation")
    );
    for section in ["summary", "to_be_implemented", "future_work"] {
        assert_eq!(schema["properties"][section]["type"], "string");
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .contains(&json!(section))
        );
    }
    assert_eq!(
        schema["properties"]["reviewed"]["items"]["$ref"],
        "#/$defs/CodeLocation"
    );
    assert_eq!(
        schema["properties"]["quiz_empty_reason"]["type"],
        json!(["string", "null"])
    );
    assert_eq!(
        schema["properties"]["quiz"]["items"]["$ref"],
        "#/$defs/QuizItem"
    );
    let item = &schema["$defs"]["QuizItem"];
    for field in ["question", "answers", "correct", "why", "proof", "level"] {
        assert!(
            item["required"].as_array().unwrap().contains(&json!(field)),
            "{field}"
        );
    }
}

#[test]
fn both_explore_schemas_ask_each_not_relevant_mark_for_its_reason_and_test() {
    for (name, schema) in [
        ("submit-question", question_schema()),
        ("submit-conclusion", conclusion_schema()),
    ] {
        assert_eq!(
            schema["properties"]["not_relevant"]["items"]["$ref"], "#/$defs/NotRelevantMark",
            "{name}"
        );
        let definitions = &schema["$defs"];
        let mark = &definitions["NotRelevantMark"];
        for field in ["path", "side", "reason"] {
            assert!(
                mark["required"].as_array().unwrap().contains(&json!(field)),
                "{name}: {field}"
            );
        }
        let reason = mark["properties"]["reason"].to_string();
        assert!(reason.contains("\"tested_mechanics\""), "{reason}");
        assert!(!reason.contains("null"), "{reason}");
        let test = &definitions["TestLocation"];
        for field in ["path", "lines"] {
            assert!(test["required"].as_array().unwrap().contains(&json!(field)));
        }
    }
}

#[test]
fn the_question_schema_asks_for_a_thesis_for_the_change_and_each_part_of_its_design() {
    let schema = question_schema();
    let definitions = &schema["$defs"];
    for (name, required) in [
        (
            "Design",
            &[
                "thesis",
                "overview",
                "data_flow",
                "algorithm",
                "alternatives",
            ][..],
        ),
        ("DesignPart", &["thesis", "body"][..]),
    ] {
        let mut fields: Vec<_> = definitions[name]["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field.as_str().unwrap())
            .collect();
        fields.sort_unstable();
        let mut expected = required.to_vec();
        expected.sort_unstable();
        assert_eq!(fields, expected, "{name}");
        assert_eq!(definitions[name]["additionalProperties"], false, "{name}");
    }
    assert_eq!(
        definitions["DesignPart"]["properties"]["thesis"]["type"],
        "string"
    );
}

#[test]
fn the_revision_schema_requires_instance_checkpoint_message_reason_and_question() {
    let schema = revision_schema();
    let required = schema["required"].as_array().unwrap();
    for field in ["instance", "checkpoint", "message", "reason", "question"] {
        assert!(required.contains(&json!(field)), "{field}");
    }
}
