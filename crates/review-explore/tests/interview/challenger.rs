use super::*;

fn applied_kickoff() -> Exploration {
    let mut exploration = exploration();
    let request = exploration.request(None, None).unwrap();
    let mut response = update(&request, Some(question(1)));
    response.topics.push(Topic {
        id: "policy".into(),
        title: "Resolution".into(),
        ..Topic::default()
    });
    assert!(exploration.apply(response).unwrap());
    exploration
}

#[test]
fn a_round_saved_with_a_challenger_loads_with_its_proposals() {
    let mut saved = serde_json::to_value(ExploreRound::new(applied_kickoff())).unwrap();
    saved["exploration"]["challenger"] = serde_json::json!(true);
    saved["exploration"]["conversation"][0]["update"]["challenger_proposals"] = serde_json::json!([
        {"title": "Lock choice", "result": "asked"},
        {"title": "Log format", "result": "retired", "reason": "policy.rs new 2 logs it"},
        {"title": "Retry policy", "result": "merged"},
        {"title": "Timeouts", "result": "kept"},
    ]);

    let round: ExploreRound = serde_json::from_value(saved).unwrap();

    assert!(round.exploration.challenger);
    let proposals = &round.exploration.conversation[0]
        .update
        .challenger_proposals;
    let read: Vec<_> = proposals
        .iter()
        .map(|proposal| (proposal.title.as_str(), proposal.result))
        .collect();
    assert_eq!(
        read,
        [
            ("Lock choice", ProposalResult::Asked),
            ("Log format", ProposalResult::Retired),
            ("Retry policy", ProposalResult::Merged),
            ("Timeouts", ProposalResult::Kept),
        ]
    );
    assert_eq!(
        proposals[1].reason.as_deref(),
        Some("policy.rs new 2 logs it")
    );
}

#[test]
fn a_turn_without_proposals_saves_as_before() {
    let exploration = applied_kickoff();

    let saved = serde_json::to_value(&exploration.conversation[0].update).unwrap();

    assert!(saved.get("challenger_proposals").is_none(), "{saved}");
}
