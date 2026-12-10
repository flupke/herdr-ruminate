use std::sync::{Arc, Mutex, PoisonError};

use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};
use tokio::sync::watch;

pub trait SettingsStore: Send + Sync + 'static {
    fn load(&self) -> Result<ExplorePageSettings, String>;

    fn save(&self, setting: ExplorePageSetting) -> Result<ExplorePageSettings, String>;
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ShownSettings {
    pub(crate) revision: u64,
    pub(crate) sound: bool,
}

pub(crate) type SettingsFeed = watch::Receiver<ShownSettings>;

#[derive(Clone)]
pub struct PageSettings {
    store: Arc<dyn SettingsStore>,
    shown: Arc<watch::Sender<ShownSettings>>,
    saving: Arc<Mutex<()>>,
}

impl PageSettings {
    pub fn new(store: impl SettingsStore) -> Self {
        Self {
            store: Arc::new(store),
            shown: Arc::new(watch::Sender::new(ShownSettings::default())),
            saving: Arc::default(),
        }
    }

    pub(crate) fn subscribe(&self) -> SettingsFeed {
        self.shown.subscribe()
    }

    pub(crate) fn shown(&self) -> ShownSettings {
        *self.shown.borrow()
    }

    pub fn refresh(&self) -> Result<(), String> {
        self.publish_from(SettingsStore::load)
    }

    pub(crate) async fn reload(&self) -> Result<(), String> {
        let settings = self.clone();
        Self::blocking(move || settings.refresh()).await
    }

    pub(crate) async fn save(&self, setting: ExplorePageSetting) -> Result<(), String> {
        let settings = self.clone();
        Self::blocking(move || settings.publish_from(|store| store.save(setting))).await
    }

    fn publish_from(
        &self,
        read: impl FnOnce(&dyn SettingsStore) -> Result<ExplorePageSettings, String>,
    ) -> Result<(), String> {
        let _saving = self.lock();
        let current = read(self.store.as_ref())?;
        self.publish(&current);
        Ok(())
    }

    async fn blocking(
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        tokio::task::spawn_blocking(work)
            .await
            .unwrap_or_else(|error| Err(error.to_string()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.saving.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, settings: &ExplorePageSettings) {
        self.shown.send_if_modified(|shown| {
            if shown.sound == settings.sound {
                return false;
            }
            shown.revision += 1;
            shown.sound = settings.sound;
            true
        });
    }
}
