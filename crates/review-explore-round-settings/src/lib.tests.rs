use super::*;

#[test]
fn settings_saved_without_a_value_take_its_default() {
    let empty: ExploreRoundSettings = serde_json::from_str("{}").unwrap();

    assert_eq!(empty, ExploreRoundSettings::default());
}

#[test]
fn settings_read_back_as_they_were_saved() {
    for (writing, saved) in [
        (WritingStyle::Plain, r#"{"writing":"plain"}"#),
        (
            WritingStyle::SimplifiedTechnicalEnglish,
            r#"{"writing":"simplified_technical_english"}"#,
        ),
        (WritingStyle::Concise, r#"{"writing":"concise"}"#),
    ] {
        let settings = ExploreRoundSettings { writing };

        assert_eq!(serde_json::to_string(&settings).unwrap(), saved);
        assert_eq!(
            serde_json::from_str::<ExploreRoundSettings>(saved).unwrap(),
            settings
        );
    }
}

#[test]
fn settings_saved_with_the_run_ahead_setting_still_read() {
    let saved: ExploreRoundSettings =
        serde_json::from_str(r#"{"writing":"plain","run_ahead":"off"}"#).unwrap();

    assert_eq!(saved.writing, WritingStyle::Plain);
}

#[test]
fn the_writing_style_cycles_through_simplified_technical_english_and_concise_back_to_plain() {
    let mut writing = WritingStyle::Plain;

    writing.cycle();
    assert_eq!(writing, WritingStyle::SimplifiedTechnicalEnglish);
    writing.cycle();
    assert_eq!(writing, WritingStyle::Concise);
    writing.cycle();
    assert_eq!(writing, WritingStyle::Plain);
}
