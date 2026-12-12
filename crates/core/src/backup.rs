//! Portable inspection snapshots. Imported bytes never become mutation input.
//! The private transaction journal, not a portable backup, authorizes rollback.
use crate::catalog::Catalog;
use kadr_platform::{
    AcPowerMode, DriverSetting, DriverValue, FileId, MutationPlatform, PowerScheme, Target, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

const SCHEMA: u32 = 1;
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PortableTarget {
    ActivePowerScheme,
    ConfiguredAcPowerMode,
    FortniteIniReadOnly,
    FortniteDriver(DriverSetting),
}

impl PortableTarget {
    fn from_target(target: Target) -> Result<Self, BackupError> {
        match target {
            Target::ActivePowerScheme => Ok(Self::ActivePowerScheme),
            Target::ConfiguredAcPowerMode => Ok(Self::ConfiguredAcPowerMode),
            Target::FileReadOnly(FileId::FortniteUserSettings) => Ok(Self::FortniteIniReadOnly),
            Target::FortniteDriver(setting) => Ok(Self::FortniteDriver(setting)),
            Target::Registry(_) => Err(BackupError::NotAllowed),
        }
    }

    fn read(&self, platform: &mut impl MutationPlatform) -> CapturedValue {
        let target = match self {
            Self::ActivePowerScheme => Target::ActivePowerScheme,
            Self::ConfiguredAcPowerMode => Target::ConfiguredAcPowerMode,
            Self::FortniteIniReadOnly => Target::FileReadOnly(FileId::FortniteUserSettings),
            Self::FortniteDriver(setting) => Target::FortniteDriver(*setting),
        };
        match platform.read(&target) {
            Ok(Value::ActivePowerScheme(scheme)) => CapturedValue::Scheme(scheme),
            Ok(Value::ConfiguredAcPowerMode(mode)) => CapturedValue::AcMode(mode),
            Ok(Value::FortniteDriver(value)) => CapturedValue::Driver(value),
            Ok(Value::FileReadOnly(value)) => CapturedValue::ReadOnly(value),
            _ => CapturedValue::Unavailable,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
    tag = "state",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum CapturedValue {
    Scheme(PowerScheme),
    AcMode(AcPowerMode),
    /// None means the file was confirmed absent, not that access failed.
    ReadOnly(Option<bool>),
    Driver(DriverValue),
    Unavailable,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub target: PortableTarget,
    pub value: CapturedValue,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    schema: u32,
    name: String,
    captured_at_unix_ms: u64,
    entries: Vec<Entry>,
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum BackupError {
    #[error("backup exceeds its size limit")]
    Size,
    #[error("invalid backup document")]
    Format,
    #[error("unsupported backup schema")]
    Schema,
    #[error("invalid backup display name")]
    Name,
    #[error("backup entry is outside the typed catalog allowlist")]
    NotAllowed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot(Wire);

impl Snapshot {
    /// Read a complete portable snapshot without changing platform state. Failed
    /// reads are recorded explicitly and never projected to default values.
    pub fn capture(
        catalog: &Catalog,
        platform: &mut impl MutationPlatform,
        name: &str,
        captured_at_unix_ms: u64,
    ) -> Result<Self, BackupError> {
        check_name(name)?;
        let entries = targets(catalog)?
            .into_iter()
            .map(|target| Entry {
                value: target.read(platform),
                target,
            })
            .collect();
        Ok(Self(Wire {
            schema: SCHEMA,
            name: name.into(),
            captured_at_unix_ms,
            entries,
        }))
    }

    pub fn import(catalog: &Catalog, bytes: &[u8]) -> Result<Self, BackupError> {
        if bytes.len() > MAX_BYTES {
            return Err(BackupError::Size);
        }
        let value: Wire = serde_json::from_slice(bytes).map_err(|_| BackupError::Format)?;
        if value.schema != SCHEMA {
            return Err(BackupError::Schema);
        }
        check_name(&value.name)?;
        let mut remaining = targets(catalog)?;
        for entry in &value.entries {
            let compatible = matches!(
                (&entry.target, &entry.value),
                (PortableTarget::ActivePowerScheme, CapturedValue::Scheme(_))
                    | (
                        PortableTarget::ConfiguredAcPowerMode,
                        CapturedValue::AcMode(_)
                    )
                    | (
                        PortableTarget::FortniteIniReadOnly,
                        CapturedValue::ReadOnly(_)
                    )
                    | (_, CapturedValue::Unavailable)
            );
            let compatible = compatible
                || matches!((&entry.target, &entry.value),
                (PortableTarget::FortniteDriver(setting), CapturedValue::Driver(value)) if value.valid_for(*setting));
            if !compatible || !remaining.remove(&entry.target) {
                return Err(BackupError::NotAllowed);
            }
        }
        // Older schema-1 snapshots predate DRS. They remain readable; those
        // missing entries do not authorize any new driver mutation.
        if remaining
            .iter()
            .any(|target| !matches!(target, PortableTarget::FortniteDriver(_)))
        {
            return Err(BackupError::NotAllowed);
        }
        Ok(Self(value))
    }

    pub fn export(&self) -> Result<Vec<u8>, BackupError> {
        serde_json::to_vec_pretty(&self.0).map_err(|_| BackupError::Format)
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.0.name
    }

    #[must_use]
    pub const fn captured_at_unix_ms(&self) -> u64 {
        self.0.captured_at_unix_ms
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.0.entries
    }
}

fn targets(catalog: &Catalog) -> Result<BTreeSet<PortableTarget>, BackupError> {
    catalog
        .iter()
        .flat_map(|tweak| tweak.operations.iter())
        .map(|op| PortableTarget::from_target(op.target()))
        .collect()
}

fn check_name(name: &str) -> Result<(), BackupError> {
    if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(BackupError::Name);
    }
    Ok(())
}

/// Manage the immutable initial snapshot in a dedicated private journal store.
/// Call while holding the same lock as mutation. A corrupt baseline cannot be
/// replaced silently; callers must distinguish that error from first launch.
pub fn ensure_initial(
    catalog: &Catalog,
    platform: &mut impl MutationPlatform,
    store: &mut impl kadr_platform::journal::JournalStore,
    now: u64,
) -> Result<Snapshot, BaselineError> {
    match store.records()?.as_slice() {
        [] => {
            // The neutral name is display-independent; localize it in the UI.
            let baseline = Snapshot::capture(catalog, platform, "initial", now)?;
            store.append(0, &baseline.export()?)?;
            Ok(baseline)
        }
        [bytes] => Ok(Snapshot::import(catalog, bytes)?),
        _ => Err(BaselineError::UnexpectedRecords),
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum BaselineError {
    #[error(transparent)]
    Backup(#[from] BackupError),
    #[error(transparent)]
    Store(#[from] kadr_platform::PlatformError),
    #[error("initial snapshot store contains more than one record")]
    UnexpectedRecords,
}
