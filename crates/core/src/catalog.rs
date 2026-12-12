use kadr_platform::{
    FileId, PlatformError, PowerScheme, RegistryKey, RegistryValue, Target, Value,
};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Auto,
    Guide,
    Detect,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Risk {
    Safe,
    TestFirst,
    Risky,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    High,
    Medium,
    Low,
    DependsOnPc,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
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
    FileReadOnly(FileId, bool),
}

impl Operation {
    #[must_use]
    pub fn target(&self) -> Target {
        match self {
            Self::RegistrySet(key, _) | Self::RegistryDelete(key) => Target::Registry(key.clone()),
            Self::PowerSchemeActivate(_) => Target::ActivePowerScheme,
            Self::FileReadOnly(id, _) => Target::FileReadOnly(*id),
        }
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
            (Self::FileReadOnly(_, read_only), Value::FileReadOnly(Some(_))) => {
                Ok(Value::FileReadOnly(Some(*read_only)))
            }
            (Self::FileReadOnly(..), Value::FileReadOnly(None)) => Err(PlatformError::Unavailable),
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
pub struct Catalog(BTreeMap<&'static str, Tweak>);

impl Catalog {
    pub fn new(tweaks: impl IntoIterator<Item = Tweak>) -> Result<Self, CatalogError> {
        let mut map = BTreeMap::new();
        let mut targets = BTreeSet::new();
        for tweak in tweaks {
            let id = tweak.id;
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._".contains(&b))
                || map.contains_key(id)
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
            map.insert(id, tweak);
        }
        Ok(Self(map))
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Tweak> {
        self.0.get(id)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Tweak> {
        self.0.values()
    }
}
