use serde::{Deserialize, Serialize};

const DEFAULT_FIRST_PORT: u16 = 8790;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ExplorePageSettings {
    pub network: NetworkAccess,
    pub sound: bool,
}

impl ExplorePageSettings {
    pub fn set(&mut self, setting: ExplorePageSetting) {
        match setting {
            ExplorePageSetting::FirstPort(port) => self.network.first_port = port,
            ExplorePageSetting::Sound(on) => self.sound = on,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplorePageSetting {
    FirstPort(u16),
    Sound(bool),
}

impl ExplorePageSetting {
    pub fn first_port(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.parse::<u16>() {
            Ok(port) if port > 0 => Ok(Self::FirstPort(port)),
            _ => Err(format!(
                "The first port must be a number from 1 to 65535, not {text:?}"
            )),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct NetworkAccess {
    pub first_port: u16,
}

impl Default for NetworkAccess {
    fn default() -> Self {
        Self {
            first_port: DEFAULT_FIRST_PORT,
        }
    }
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
