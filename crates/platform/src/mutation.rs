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
    FileReadOnly(FileId),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Registry(Option<RegistryValue>),
    ActivePowerScheme(PowerScheme),
    FileReadOnly(Option<bool>),
}

impl Target {
    #[must_use]
    pub fn accepts(&self, value: &Value) -> bool {
        matches!(
            (self, value),
            (Self::Registry(_), Value::Registry(_))
                | (Self::ActivePowerScheme, Value::ActivePowerScheme(_))
                | (Self::FileReadOnly(_), Value::FileReadOnly(_))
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
    fn file_read_only(&mut self, id: FileId) -> Result<Option<bool>>;
    fn set_file_read_only(&mut self, id: FileId, read_only: bool) -> Result<()>;
}

/// Typed dispatch shared by the engine and platform implementations. Engine input
/// is a catalog ID, not a caller-constructed target. No raw paths cross IPC.
pub trait MutationPlatform: Registry + Power + Files {
    fn read(&mut self, target: &Target) -> Result<Value> {
        match target {
            Target::Registry(key) => self.registry_value(key).map(Value::Registry),
            Target::ActivePowerScheme => self.active_scheme().map(Value::ActivePowerScheme),
            Target::FileReadOnly(id) => self.file_read_only(*id).map(Value::FileReadOnly),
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
            (Target::FileReadOnly(id), Value::FileReadOnly(Some(read_only))) => {
                self.set_file_read_only(*id, *read_only)
            }
            _ => Err(PlatformError::InvalidValue),
        }
    }
}

impl<T: Registry + Power + Files> MutationPlatform for T {}
