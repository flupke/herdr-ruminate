use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};

use super::past::{PAST, change, with_past};
use super::*;
use crate::{PageSettings, PastRoundsPublisher, SettingsStore};

#[derive(Clone, Default)]
struct Store {
    saved: Arc<Mutex<ExplorePageSettings>>,
    refuses: bool,
}

impl Store {
    fn sound(&self) -> bool {
        lock(&self.saved).sound
    }

    fn set_sound(&self, on: bool) {
        lock(&self.saved).sound = on;
    }
}

impl SettingsStore for Store {
    fn load(&self) -> Result<ExplorePageSettings, String> {
        Ok(lock(&self.saved).clone())
    }

    fn save(&self, setting: ExplorePageSetting) -> Result<ExplorePageSettings, String> {
        if self.refuses {
            return Err("settings.json is read only".into());
        }
        let mut saved = lock(&self.saved);
        saved.set(setting);
        Ok(saved.clone())
    }
}

fn with_settings(mut owner: Owner, store: &Store) -> Owner {
    owner.settings = Some(PageSettings::new(store.clone()));
    owner
}

fn sound(state: &Value) -> bool {
    state["params"]["view"]["sound"].as_bool().unwrap()
}

fn settings_seq(state: &Value) -> u64 {
    state["params"]["seq"]["settings"].as_u64().unwrap()
}

async fn turn_sound(socket: &mut Socket, id: u64, on: bool) -> Value {
    request(
        socket,
        json!({ "id": id, "method": "sound", "params": { "on": on } }),
    )
    .await;
    reply(socket, id).await
}

#[tokio::test]
async fn the_sound_turned_on_in_one_page_is_saved_and_shows_in_every_open_page() {
    let store = Store::default();
    let owner = with_settings(Owner::new(working("turn-1")), &store);
    let address = serve(owner).await;
    let mut first = Upgrade::of(address).connect(address).await.unwrap();
    let mut second = Upgrade::of(address).connect(address).await.unwrap();
    let opened = next(&mut first).await;
    assert!(!sound(&opened));
    next(&mut second).await;

    let reply = turn_sound(&mut first, 1, true).await;

    assert_eq!(applied(&reply), Some(true), "{reply}");
    assert!(store.sound());
    let pushed = next(&mut second).await;
    assert!(sound(&pushed));
    assert!(settings_seq(&pushed) > settings_seq(&opened));
}

#[tokio::test]
async fn a_page_that_opens_reads_the_sound_another_reviewer_saved_and_tells_the_open_pages() {
    let store = Store::default();
    store.set_sound(true);
    let owner = with_settings(Owner::new(working("turn-1")), &store);
    let address = serve(owner).await;
    let mut first = Upgrade::of(address).connect(address).await.unwrap();
    assert!(sound(&next(&mut first).await));

    store.set_sound(false);
    let mut second = Upgrade::of(address).connect(address).await.unwrap();

    assert!(!sound(&next(&mut second).await));
    assert!(!sound(&next(&mut first).await));
}

#[tokio::test]
async fn the_sound_changes_from_a_past_round_too() {
    let store = Store::default();
    let publisher = PastRoundsPublisher::default();
    let owner = with_past(
        with_settings(Owner::new(working("turn-1")), &store),
        &publisher,
        vec![change(&[PAST])],
    );
    let address = serve(owner).await;
    let path = format!("/ws?past={PAST}");
    let mut socket = Upgrade::of(address)
        .connect_to(address, &path)
        .await
        .unwrap();
    next(&mut socket).await;

    let reply = turn_sound(&mut socket, 1, true).await;

    assert_eq!(applied(&reply), Some(true), "{reply}");
    assert!(store.sound());
}

#[tokio::test]
async fn a_sound_setting_the_store_refuses_shows_why() {
    let store = Store {
        refuses: true,
        ..Store::default()
    };
    let owner = with_settings(Owner::new(working("turn-1")), &store);
    let address = serve(owner).await;
    let mut socket = Upgrade::of(address).connect(address).await.unwrap();
    next(&mut socket).await;

    let reply = turn_sound(&mut socket, 1, true).await;

    let card = &reply["error"]["data"];
    assert_eq!(card["title"], "Your setting was not saved", "{reply}");
    assert_eq!(card["reason"], "settings.json is read only");
}

#[tokio::test]
async fn an_open_page_follows_the_sound_another_reviewer_saves() {
    let store = Store::default();
    let owner = with_settings(Owner::new(working("turn-1")), &store);
    let settings = owner.settings.clone().unwrap();
    let address = serve(owner).await;
    let mut socket = Upgrade::of(address).connect(address).await.unwrap();
    assert!(!sound(&next(&mut socket).await));

    store.set_sound(true);
    settings.refresh().unwrap();

    assert!(sound(&next(&mut socket).await));
}
