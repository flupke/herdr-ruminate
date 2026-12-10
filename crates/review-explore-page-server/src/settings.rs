use std::sync::{Arc, Mutex, PoisonError};

use review_explore_page::SettingsStore;
use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};

#[derive(Clone, Default)]
pub(crate) struct SessionSettings(Arc<Mutex<ExplorePageSettings>>);

impl SessionSettings {
    fn lock(&self) -> std::sync::MutexGuard<'_, ExplorePageSettings> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SettingsStore for SessionSettings {
    fn load(&self) -> Result<ExplorePageSettings, String> {
        Ok(self.lock().clone())
    }

    fn save(&self, setting: ExplorePageSetting) -> Result<ExplorePageSettings, String> {
        let mut saved = self.lock();
        saved.set(setting);
        Ok(saved.clone())
    }
}
