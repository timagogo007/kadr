use crate::{PlatformError, Result};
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
    File(FileId),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Registry(Option<RegistryValue>),
    ActivePowerScheme(PowerScheme),
    File(Option<FileValue>),
}

impl Target {
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        matches!(
            (self, value),
            (Self::Registry(_), Value::Registry(_))
                | (Self::ActivePowerScheme, Value::ActivePowerScheme(_))
                | (Self::File(_), Value::File(_))
        )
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
}

pub trait Files {
    fn file(&mut self, id: FileId) -> Result<Option<FileValue>>;
    fn set_file(&mut self, id: FileId, value: Option<&FileValue>) -> Result<()>;
}

/// Typed dispatch shared by the engine and platform implementations. Engine input
/// is a catalog ID, not a caller-constructed target. No raw paths cross IPC.
pub trait MutationPlatform: Registry + Power + Files {
    fn read(&mut self, target: &Target) -> Result<Value> {
        match target {
            Target::Registry(key) => self.registry_value(key).map(Value::Registry),
            Target::ActivePowerScheme => self.active_scheme().map(Value::ActivePowerScheme),
            Target::File(id) => self.file(*id).map(Value::File),
        }
    }

    fn write(&mut self, target: &Target, value: &Value) -> Result<()> {
        match (target, value) {
            (Target::Registry(key), Value::Registry(value)) => {
                self.set_registry_value(key, value.as_ref())
            }
            (Target::ActivePowerScheme, Value::ActivePowerScheme(scheme)) => {
                self.activate_scheme(*scheme)
            }
            (Target::File(id), Value::File(value)) => self.set_file(*id, value.as_ref()),
            _ => Err(PlatformError::InvalidValue),
        }
    }
}

impl<T: Registry + Power + Files> MutationPlatform for T {}
