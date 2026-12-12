use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Language {
    #[default]
    English,
    Russian,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleCopy {
    pub title: String,
    /// Explanation or manual instructions, independent of how the client
    /// formats the fact values and units.
    pub detail: String,
    pub action: Option<String>,
}

pub type RuleCopies = BTreeMap<String, RuleCopy>;

/// Built-in copy only. A selected language is applied to saved rule IDs at
/// render time, not baked into a scan. A frontend can also load the JSON assets.
pub fn rule_copy(language: Language) -> Result<RuleCopies, serde_json::Error> {
    let source = match language {
        Language::English => include_str!("../../locales/diagnostics.en.json"),
        Language::Russian => include_str!("../../locales/diagnostics.ru.json"),
    };
    serde_json::from_str(source)
}
