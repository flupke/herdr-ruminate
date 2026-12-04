use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ExploreRoundSettings {
    pub writing: WritingStyle,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WritingStyle {
    Plain,
    #[default]
    SimplifiedTechnicalEnglish,
    Concise,
}

impl WritingStyle {
    pub fn is_plain(&self) -> bool {
        *self == Self::Plain
    }

    pub fn cycle(&mut self) {
        *self = match self {
            Self::Plain => Self::SimplifiedTechnicalEnglish,
            Self::SimplifiedTechnicalEnglish => Self::Concise,
            Self::Concise => Self::Plain,
        };
    }
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
