use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Ru,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    schema: u8,
    pub language: Language,
    pub theme: Theme,
    pub restore_point: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            schema: 1,
            language: Language::En,
            theme: Theme::Dark,
            restore_point: true,
        }
    }
}

impl Preferences {
    pub fn supported(self) -> bool {
        self.schema == 1
    }

    pub fn decode(bytes: Option<&[u8]>) -> Self {
        bytes
            .and_then(|bytes| serde_json::from_slice::<Self>(bytes).ok())
            .filter(|value| value.supported())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_or_fall_back_as_a_whole() {
        let choice = Preferences {
            language: Language::Ru,
            theme: Theme::Light,
            restore_point: false,
            ..Preferences::default()
        };
        assert_eq!(
            Preferences::decode(Some(&serde_json::to_vec(&choice).unwrap())),
            choice
        );
        assert_eq!(Preferences::decode(None), Preferences::default());
        for invalid in [
            br#"{"schema":1,"language":"ru","theme":"system","restore_point":true}"#.as_slice(),
            br#"{"schema":1,"language":"pl","theme":"light","restore_point":true}"#,
            br#"{"schema":2,"language":"ru","theme":"light","restore_point":true}"#,
            br#"{"schema":1,"language":"ru","theme":"light","restore_point":"yes"}"#,
            br#"{"schema":1,"language":"#,
        ] {
            assert_eq!(Preferences::decode(Some(invalid)), Preferences::default());
        }
    }
}
