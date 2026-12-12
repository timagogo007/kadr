//! Closed, DWORD-only NVIDIA profile settings. Numbers come from NVIDIA's
//! NvApiDriverSettings.h, revision 51e5aae4bc40c3ccd3fb7d4dfd94256e7bfc496e.
use crate::{PlatformError, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverSetting {
    Power,
    Vsync,
    FrameLimit,
}

impl DriverSetting {
    pub const ALL: [Self; 3] = [Self::Power, Self::Vsync, Self::FrameLimit];
    pub const VSYNC_APP: u32 = 0x60925292;

    #[must_use]
    pub const fn id(self) -> u32 {
        match self {
            Self::Power => 0x1057eb71,
            Self::Vsync => 0x00a879cf,
            Self::FrameLimit => 0x10835002,
        }
    }

    #[must_use]
    pub const fn recommended(self) -> u32 {
        match self {
            Self::Power => 1,
            Self::Vsync => Self::VSYNC_APP,
            Self::FrameLimit => 0,
        }
    }

    #[must_use]
    pub const fn accepts(self, value: u32) -> bool {
        match self {
            Self::Power => value <= 5,
            Self::Vsync => matches!(
                value,
                Self::VSYNC_APP
                    | 0x08416747
                    | 0x47814940
                    | 0x32610244
                    | 0x71271021
                    | 0x13245256
                    | 0x18888888
            ),
            Self::FrameLimit => value <= 0x3ff,
        }
    }

    #[must_use]
    pub const fn forces_vsync(value: u32) -> bool {
        matches!(
            value,
            0x47814940 | 0x32610244 | 0x71271021 | 0x13245256 | 0x18888888
        )
    }
}

/// Effective DWORD and its origin. Only User represents an explicit override
/// in the application profile. Equal numbers from different origins differ.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverOrigin {
    Absent,
    User(u32),
    Predefined(u32),
    Global(u32),
    Base(u32),
    Default(u32),
}

impl DriverOrigin {
    #[must_use]
    pub const fn dword(self) -> Option<u32> {
        match self {
            Self::Absent => None,
            Self::User(n)
            | Self::Predefined(n)
            | Self::Global(n)
            | Self::Base(n)
            | Self::Default(n) => Some(n),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DriverValue {
    /// Opaque digest of installation path, DRS profile and its app association.
    pub profile: [u8; 32],
    pub origin: DriverOrigin,
}

impl DriverValue {
    #[must_use]
    pub fn valid_for(self, setting: DriverSetting) -> bool {
        self.profile != [0; 32] && self.origin.dword().is_none_or(|n| setting.accepts(n))
    }
}

pub trait DriverProfiles {
    fn driver_value(&mut self, _setting: DriverSetting) -> Result<DriverValue> {
        Err(PlatformError::Unavailable)
    }
    fn set_driver_value(
        &mut self,
        _setting: DriverSetting,
        _expected: DriverValue,
        _value: DriverValue,
    ) -> Result<()> {
        Err(PlatformError::Unavailable)
    }
    fn nvidia_profile(&mut self) -> Result<crate::DriverProfile> {
        Err(PlatformError::Unavailable)
    }
    fn driver_primary_millihz(&mut self) -> Result<u32> {
        Err(PlatformError::Unavailable)
    }
}

/// Compare against a single known primary display, never an arbitrary monitor.
pub fn primary_display_refresh(displays: &[crate::DisplayRefresh]) -> Result<u32> {
    let mut primary = displays.iter().filter(|display| display.primary);
    let hz = primary
        .next()
        .and_then(|d| d.current_millihz)
        .filter(|&n| n > 0)
        .ok_or(PlatformError::Unavailable)?;
    if primary.next().is_some() {
        return Err(PlatformError::InvalidValue);
    }
    Ok(hz)
}
