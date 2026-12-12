use kadr_platform::{
    AcPowerMode, DriverOrigin, DriverSetting, DriverValue, FileId, MutationPlatform, PlatformError,
    PowerScheme, RegistryKey, RegistryValue, Target, Value,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

mod definitions;

pub fn production() -> Result<Catalog, CatalogError> {
    Catalog::new(definitions::entries())
}

/// Selects a bundled locale; no user-supplied paths are resolved.
#[must_use]
pub fn copy_json(language: crate::diagnostics::Language) -> &'static str {
    use crate::diagnostics::Language::{English, Russian};
    match language {
        English => include_str!("../locales/catalog.en.json"),
        Russian => include_str!("../locales/catalog.ru.json"),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Auto,
    Guide,
    Detect,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Safe,
    TestFirst,
    Risky,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    High,
    Medium,
    Low,
    DependsOnPc,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    Reboot,
    RestartGame,
    VisualChange,
    Repair,
    GameSettings,
    Nvidia,
    Laptop,
    Wifi,
}

/// Declarative operations. Only compiled catalog definitions can select targets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operation {
    RegistrySet(RegistryKey, RegistryValue),
    RegistryDelete(RegistryKey),
    PowerSchemeActivate(PowerScheme),
    PowerModeSet(AcPowerMode),
    FileReadOnly(FileId, bool),
    DriverProfileSetting(DriverSetting),
}

impl Operation {
    #[must_use]
    pub fn target(&self) -> Target {
        match self {
            Self::RegistrySet(key, _) | Self::RegistryDelete(key) => Target::Registry(key.clone()),
            Self::PowerSchemeActivate(_) => Target::ActivePowerScheme,
            Self::PowerModeSet(_) => Target::ConfiguredAcPowerMode,
            Self::FileReadOnly(id, _) => Target::FileReadOnly(*id),
            Self::DriverProfileSetting(setting) => Target::FortniteDriver(*setting),
        }
    }

    pub(crate) fn check_apply(
        &self,
        platform: &mut impl MutationPlatform,
    ) -> Result<(), PlatformError> {
        match self {
            Self::PowerSchemeActivate(scheme) => {
                if !platform.scheme_installed(*scheme)? {
                    return Err(PlatformError::Unavailable);
                }
                platform.check_scheme_write(*scheme)
            }
            Self::PowerModeSet(_) => {
                if platform.active_scheme()? != PowerScheme::BALANCED
                    || platform.scheme_installed(PowerScheme::HIGH_PERFORMANCE)?
                {
                    return Err(PlatformError::Unavailable);
                }
                platform.check_ac_mode_write()
            }
            Self::FileReadOnly(id, _) => {
                if platform.fortnite_running()? {
                    return Err(PlatformError::GameRunning);
                }
                platform.check_file_read_only_write(*id)
            }
            Self::DriverProfileSetting(_) if platform.fortnite_running()? => {
                Err(PlatformError::GameRunning)
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn check_values(
        &self,
        platform: &mut impl MutationPlatform,
        before: &Value,
        after: &Value,
    ) -> Result<(), PlatformError> {
        if let (Self::DriverProfileSetting(DriverSetting::FrameLimit), Value::FortniteDriver(value)) =
            (self, before)
            && before != after
        {
            let cap = value.origin.dword().ok_or(PlatformError::Unavailable)?;
            if cap * 1_000 + crate::diagnostics::thresholds::FPS_CAP_TOLERANCE_MILLI
                >= platform.driver_primary_millihz()?
            {
                return Err(PlatformError::Unavailable);
            }
        }
        Ok(())
    }

    pub(crate) fn desired(&self, before: &Value) -> Result<Value, PlatformError> {
        match (self, before) {
            (Self::RegistrySet(_, value), Value::Registry(_)) => {
                Ok(Value::Registry(Some(value.clone())))
            }
            (Self::RegistryDelete(_), Value::Registry(_)) => Ok(Value::Registry(None)),
            (Self::PowerSchemeActivate(scheme), Value::ActivePowerScheme(_)) => {
                Ok(Value::ActivePowerScheme(*scheme))
            }
            (Self::PowerModeSet(mode), Value::ConfiguredAcPowerMode(_)) => {
                Ok(Value::ConfiguredAcPowerMode(*mode))
            }
            (Self::FileReadOnly(_, read_only), Value::FileReadOnly(Some(_))) => {
                Ok(Value::FileReadOnly(Some(*read_only)))
            }
            (Self::FileReadOnly(..), Value::FileReadOnly(None)) => Err(PlatformError::Unavailable),
            (Self::DriverProfileSetting(setting), Value::FortniteDriver(value))
                if value.valid_for(*setting) =>
            {
                let desired = setting.recommended();
                let matches = value.origin.dword() == Some(desired);
                let change = match setting {
                    DriverSetting::Power => !matches,
                    DriverSetting::Vsync => value
                        .origin
                        .dword()
                        .is_some_and(DriverSetting::forces_vsync),
                    DriverSetting::FrameLimit => value.origin.dword().is_some_and(|n| n != 0),
                };
                Ok(Value::FortniteDriver(if change {
                    DriverValue {
                        origin: DriverOrigin::User(desired),
                        ..*value
                    }
                } else {
                    *value
                }))
            }
            _ => Err(PlatformError::InvalidValue),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tweak {
    pub id: &'static str,
    pub category: &'static str,
    pub subcategory: &'static str,
    pub name_key: &'static str,
    pub summary_key: &'static str,
    pub details_key: &'static str,
    pub sources: &'static [&'static str],
    pub kind: Kind,
    pub risk: Risk,
    pub effect: Effect,
    pub flags: &'static [Flag],
    pub operations: Vec<Operation>,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum CatalogError {
    #[error("invalid or duplicate tweak ID: {0}")]
    Id(&'static str),
    #[error("missing or invalid metadata for: {0}")]
    Metadata(&'static str),
    #[error("operation list not valid for tweak kind: {0}")]
    Operations(&'static str),
    #[error("mutation target is shared or listed more than once: {0}")]
    DuplicateTarget(&'static str),
}

#[derive(Default)]
pub struct Catalog {
    tweaks: Vec<Tweak>,
    index: BTreeMap<&'static str, usize>,
}

impl Catalog {
    pub fn new(tweaks: impl IntoIterator<Item = Tweak>) -> Result<Self, CatalogError> {
        let mut index = BTreeMap::new();
        let mut ordered = Vec::new();
        let mut targets = BTreeSet::new();
        for tweak in tweaks {
            let id = tweak.id;
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._".contains(&b))
                || index.contains_key(id)
            {
                return Err(CatalogError::Id(id));
            }
            if [
                tweak.category,
                tweak.subcategory,
                tweak.name_key,
                tweak.summary_key,
                tweak.details_key,
            ]
            .contains(&"")
                || tweak.sources.is_empty()
                || tweak
                    .sources
                    .iter()
                    .any(|url| !url.starts_with("https://") || url.len() <= 8)
            {
                return Err(CatalogError::Metadata(id));
            }
            if (tweak.kind == Kind::Auto) == tweak.operations.is_empty() {
                return Err(CatalogError::Operations(id));
            }
            for op in &tweak.operations {
                let target = op.target();
                // Windows registry identifiers are case-insensitive. Until real
                // path resolution, accept ASCII catalog keys and compare folded.
                let target = if let Target::Registry(mut key) = target {
                    if !key.subkey.is_ascii()
                        || !key.name.is_ascii()
                        || key.subkey.is_empty()
                        || key.subkey.split('\\').any(str::is_empty)
                        || key
                            .subkey
                            .bytes()
                            .chain(key.name.bytes())
                            .any(|byte| byte.is_ascii_control())
                    {
                        return Err(CatalogError::Operations(id));
                    }
                    key.subkey.make_ascii_lowercase();
                    key.name.make_ascii_lowercase();
                    Target::Registry(key)
                } else {
                    target
                };
                if !targets.insert(target) {
                    return Err(CatalogError::DuplicateTarget(id));
                }
            }
            index.insert(id, ordered.len());
            ordered.push(tweak);
        }
        Ok(Self {
            tweaks: ordered,
            index,
        })
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Tweak> {
        self.index.get(id).map(|&position| &self.tweaks[position])
    }
    pub fn iter(&self) -> impl Iterator<Item = &Tweak> {
        self.tweaks.iter()
    }
}

/// Optional bulk actions default off. Findings are trusted rule outputs, not a
/// frontend assertion that a repair is needed.
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionOptions {
    pub game_settings: bool,
    pub visual_changes: bool,
}

pub fn select_safe<'a>(
    catalog: &Catalog,
    previews: &'a [crate::engine::Preview],
    diagnosed_repairs: &BTreeSet<&str>,
    options: SelectionOptions,
) -> Vec<&'a crate::engine::Preview> {
    use crate::engine::State;
    catalog
        .iter()
        .filter(|tweak| {
            tweak.kind == Kind::Auto
                && tweak.risk == Risk::Safe
                && tweak.id != "win.mpo_off"
                && !tweak.flags.contains(&Flag::Nvidia)
                && (!tweak.flags.contains(&Flag::Repair) || diagnosed_repairs.contains(tweak.id))
                && (!tweak.flags.contains(&Flag::GameSettings) || options.game_settings)
                && (!tweak.flags.contains(&Flag::VisualChange) || options.visual_changes)
        })
        .filter_map(|tweak| {
            previews.iter().find(|preview| {
                preview.tweak == tweak.id
                    && matches!(preview.state, State::NotApplied | State::Partial)
                    && preview.unavailable.is_none()
                    && preview
                        .changes
                        .iter()
                        .any(|delta| delta.before != delta.after)
            })
        })
        .collect()
}
