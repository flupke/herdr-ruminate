use super::*;

#[test]
fn settings_saved_without_a_value_take_its_default() {
    let empty: ExplorePageSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, ExplorePageSettings::default());

    let legacy: ExplorePageSettings = serde_json::from_str(
        r#"{"pane_starts":"in_pane","network":{"enabled":false,"interface":"tailscale0","first_port":9000}}"#,
    )
    .unwrap();
    assert_eq!(legacy.network.first_port, 9000);
}

#[test]
fn settings_read_back_as_they_were_saved() {
    let saved = r#"{"network":{"first_port":9000},"sound":true}"#;
    let settings = ExplorePageSettings {
        network: NetworkAccess { first_port: 9000 },
        sound: true,
    };

    assert_eq!(serde_json::to_string(&settings).unwrap(), saved);
    assert_eq!(
        serde_json::from_str::<ExplorePageSettings>(saved).unwrap(),
        settings
    );
}

#[test]
fn the_first_port_is_a_number_from_1_to_65535() {
    assert_eq!(
        ExplorePageSetting::first_port(" 8800 "),
        Ok(ExplorePageSetting::FirstPort(8800))
    );
    for refused in ["0", "65536", "", "eighty", "-1"] {
        assert!(
            ExplorePageSetting::first_port(refused).is_err(),
            "{refused:?}"
        );
    }
}
