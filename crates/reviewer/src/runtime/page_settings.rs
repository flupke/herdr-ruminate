use review_explore_page::{PageSettings, SettingsStore};
use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};
use review_store::ReviewStore;

use crate::watcher::RepositoryWatcher;

pub(super) fn watched(store: &ReviewStore, watcher: &RepositoryWatcher) -> PageSettings {
    let settings = PageSettings::new(StoredPageSettings(store.clone()));
    let refreshed = settings.clone();
    watcher.watch_state_file(store.settings_path(), move |event| {
        if event.is_ok() {
            let _ = refreshed.refresh();
        }
    });
    settings
}

struct StoredPageSettings(ReviewStore);

impl SettingsStore for StoredPageSettings {
    fn load(&self) -> Result<ExplorePageSettings, String> {
        self.0
            .explore_page_settings()
            .map_err(|error| error.to_string())
    }

    fn save(&self, setting: ExplorePageSetting) -> Result<ExplorePageSettings, String> {
        self.0
            .save_explore_page_setting(setting)
            .map_err(|error| error.to_string())
    }
}
