use crate::{DriverProfiles, DriverSetting, DriverValue, PlatformError, Processes, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryKey {
    pub hive: RegistryHive,
    pub subkey: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryHive {
    LocalMachine,
    InteractiveUser,
}

/// Preserve the native type and bytes, including unknown types and string padding.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryValue {
    pub kind: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PowerScheme(pub [u8; 16]);

impl PowerScheme {
    // UUID text order; convert at the native GUID boundary, not via transmute.
    pub const BALANCED: Self = Self(0x381b4222f69441f09685ff5bb260df2eu128.to_be_bytes());
    pub const HIGH_PERFORMANCE: Self = Self(0x8c5e7fdae8bf4a969a85a6e23a8c635cu128.to_be_bytes());
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcPowerMode {
    Efficiency,
    Balanced,
    Performance,
}

impl AcPowerMode {
    #[must_use]
    pub const fn guid(self) -> [u8; 16] {
        let id: u128 = match self {
            Self::Efficiency => 0x961cc77725474f9d81747d86181b8a7a,
            Self::Balanced => 0,
            Self::Performance => 0xded574b545a04f42873746345c09c238,
        };
        id.to_be_bytes()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileId {
    FortniteUserSettings,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileValue {
    pub bytes: Vec<u8>,
    pub read_only: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Registry(RegistryKey),
    ActivePowerScheme,
    ConfiguredAcPowerMode,
    FileReadOnly(FileId),
    FortniteDriver(DriverSetting),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Registry(Option<RegistryValue>),
    ActivePowerScheme(PowerScheme),
    ConfiguredAcPowerMode(AcPowerMode),
    FileReadOnly(Option<bool>),
    FortniteDriver(DriverValue),
}

impl Target {
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        if let (Self::FortniteDriver(setting), Value::FortniteDriver(value)) = (self, value) {
            return value.valid_for(*setting);
        }
        matches!(
            (self, value),
            (Self::Registry(_), Value::Registry(_))
                | (Self::ActivePowerScheme, Value::ActivePowerScheme(_))
                | (Self::ConfiguredAcPowerMode, Value::ConfiguredAcPowerMode(_))
                | (Self::FileReadOnly(_), Value::FileReadOnly(_))
        )
    }

    /// Profile replacement is never an overridable value conflict.
    #[must_use]
    pub fn same_binding(&self, a: &Value, b: &Value) -> bool {
        self.accepts(a)
            && self.accepts(b)
            && match (a, b) {
                (Value::FortniteDriver(a), Value::FortniteDriver(b)) => a.profile == b.profile,
                _ => true,
            }
    }
}

pub trait Registry {
    fn registry_value(&mut self, key: &RegistryKey) -> Result<Option<RegistryValue>>;
    fn set_registry_value(
        &mut self,
        key: &RegistryKey,
        value: Option<&RegistryValue>,
    ) -> Result<()>;
}

pub trait Power {
    fn active_scheme(&mut self) -> Result<PowerScheme>;
    fn activate_scheme(&mut self, scheme: PowerScheme) -> Result<()>;
    fn check_scheme_write(&mut self, _scheme: PowerScheme) -> Result<()> {
        Ok(())
    }
    /// Check exact scheme identity, not a display name or the GUID of a personality.
    fn scheme_installed(&mut self, _scheme: PowerScheme) -> Result<bool> {
        Err(PlatformError::Unavailable)
    }
    /// Read the configured AC vote, not the effective mode or DC vote.
    fn configured_ac_mode(&mut self) -> Result<AcPowerMode> {
        Err(PlatformError::Unavailable)
    }
    fn check_ac_mode_write(&mut self) -> Result<()> {
        Ok(())
    }
    fn set_configured_ac_mode(&mut self, _mode: AcPowerMode) -> Result<()> {
        Err(PlatformError::Unavailable)
    }
}

pub trait Files {
    fn file(&mut self, id: FileId) -> Result<Option<FileValue>>;
    fn file_read_only(&mut self, id: FileId) -> Result<Option<bool>>;
    fn check_file_read_only_write(&mut self, _id: FileId) -> Result<()> {
        Ok(())
    }
    fn set_file_read_only(&mut self, id: FileId, read_only: bool) -> Result<()>;
}

/// Typed dispatch shared by the engine and platform implementations. Engine input
/// is a catalog ID, not a caller-constructed target. No raw paths cross IPC.
pub trait MutationPlatform: Registry + Power + Files + Processes + DriverProfiles {
    fn read(&mut self, target: &Target) -> Result<Value> {
        match target {
            Target::Registry(key) => self.registry_value(key).map(Value::Registry),
            Target::ActivePowerScheme => self.active_scheme().map(Value::ActivePowerScheme),
            Target::ConfiguredAcPowerMode => {
                self.configured_ac_mode().map(Value::ConfiguredAcPowerMode)
            }
            Target::FileReadOnly(id) => self.file_read_only(*id).map(Value::FileReadOnly),
            Target::FortniteDriver(setting) => {
                self.driver_value(*setting).map(Value::FortniteDriver)
            }
        }
    }

    fn write(&mut self, target: &Target, expected: &Value, value: &Value) -> Result<()> {
        if !target.same_binding(expected, value) {
            return Err(PlatformError::InvalidValue);
        }
        match (target, value) {
            (Target::FortniteDriver(setting), Value::FortniteDriver(value)) => {
                let Value::FortniteDriver(expected) = expected else {
                    return Err(PlatformError::InvalidValue);
                };
                if self.fortnite_running()? {
                    return Err(PlatformError::GameRunning);
                }
                self.set_driver_value(*setting, *expected, *value)
            }
            (Target::Registry(key), Value::Registry(value)) => {
                self.set_registry_value(key, value.as_ref())
            }
            (Target::ActivePowerScheme, Value::ActivePowerScheme(scheme)) => {
                if !self.scheme_installed(*scheme)? {
                    return Err(PlatformError::Unavailable);
                }
                self.activate_scheme(*scheme)
            }
            (Target::ConfiguredAcPowerMode, Value::ConfiguredAcPowerMode(mode)) => {
                self.set_configured_ac_mode(*mode)
            }
            (Target::FileReadOnly(id), Value::FileReadOnly(Some(read_only))) => {
                if self.fortnite_running()? {
                    return Err(PlatformError::GameRunning);
                }
                self.set_file_read_only(*id, *read_only)
            }
            _ => Err(PlatformError::InvalidValue),
        }
    }
}

impl<T: Registry + Power + Files + Processes + DriverProfiles> MutationPlatform for T {}
