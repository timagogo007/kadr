use super::{LocalAlloc, WindowsPlatform, error, status, wide};
use crate::{
    AcPowerMode, PlatformError, Power, PowerDetails, PowerMode, PowerPlan, PowerScheme, Result,
};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, FreeLibrary},
    System::{
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Power::{
            ACCESS_ACTIVE_SCHEME, ACCESS_SCHEME, PowerEnumerate, PowerGetActiveScheme,
            PowerReadACValueIndex, PowerSetActiveScheme, PowerSettingAccessCheck,
        },
    },
};
use windows_sys::core::GUID;

fn from_guid(g: GUID) -> PowerScheme {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&g.data1.to_be_bytes());
    bytes[4..6].copy_from_slice(&g.data2.to_be_bytes());
    bytes[6..8].copy_from_slice(&g.data3.to_be_bytes());
    bytes[8..].copy_from_slice(&g.data4);
    PowerScheme(bytes)
}

fn to_guid(s: PowerScheme) -> GUID {
    GUID::from_u128(u128::from_be_bytes(s.0))
}

const SAVER: PowerScheme = PowerScheme(0xa184130835414fabbc81f71556f20b4au128.to_be_bytes());
// Processor subgroup and Maximum processor performance state (PROCTHROTTLEMAX).
const CPU_SUBGROUP: GUID = GUID::from_u128(0x5453325182be482496c147b60b740d00);
const MAX_CPU: GUID = GUID::from_u128(0xbc5038f723e0496096da33abaf5935ec);

impl Power for WindowsPlatform<'_> {
    fn active_scheme(&mut self) -> Result<PowerScheme> {
        let mut result = LocalAlloc::<GUID>(null_mut());
        // SAFETY: reserved input is null. On success the API allocates one GUID.
        status(unsafe { PowerGetActiveScheme(null_mut(), &mut result.0) })?;
        if result.0.is_null() {
            return Err(PlatformError::InvalidValue);
        }
        // SAFETY: pointer is non-null and the successful call initialized it.
        Ok(from_guid(unsafe { *result.0 }))
    }

    fn activate_scheme(&mut self, scheme: PowerScheme) -> Result<()> {
        self.require_user()?;
        if !self.scheme_installed(scheme)? {
            return Err(PlatformError::Unavailable);
        }
        let guid = to_guid(scheme);
        let current = to_guid(self.active_scheme()?);
        // SAFETY: documented policy check selectors and valid scheme GUIDs.
        status(unsafe { PowerSettingAccessCheck(ACCESS_ACTIVE_SCHEME, null()) })?;
        status(unsafe { PowerSettingAccessCheck(ACCESS_SCHEME, &guid) })?;
        status(unsafe { PowerSettingAccessCheck(ACCESS_SCHEME, &current) })?;
        self.require_user()?;
        // SAFETY: documented setter; reserved argument must be null. The
        // transaction engine has durably backed up the change before the call.
        status(unsafe { PowerSetActiveScheme(null_mut(), &guid) })
    }

    fn scheme_installed(&mut self, scheme: PowerScheme) -> Result<bool> {
        for index in 0..4096 {
            let mut guid = GUID::default();
            let mut len = size_of::<GUID>() as u32;
            // SAFETY: documented ACCESS_SCHEME mode with null reserved/selector
            // arguments; buffer is aligned and exactly len bytes long.
            let code = unsafe {
                PowerEnumerate(
                    null_mut(),
                    null(),
                    null(),
                    ACCESS_SCHEME,
                    index,
                    (&raw mut guid).cast(),
                    &mut len,
                )
            };
            if code == ERROR_NO_MORE_ITEMS {
                return Ok(false);
            }
            status(code)?;
            if len as usize != size_of::<GUID>() {
                return Err(PlatformError::InvalidValue);
            }
            if from_guid(guid) == scheme {
                return Ok(true);
            }
        }
        Err(PlatformError::InvalidValue)
    }

    fn configured_ac_mode(&mut self) -> Result<AcPowerMode> {
        // SAFETY: load only the system copy, with an absolute search policy.
        let module = unsafe {
            LoadLibraryExW(
                wide("powrprof.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(super::last_error());
        }
        // SAFETY: module is loaded; function name and ABI are documented by Win32.
        let code = unsafe {
            let address =
                GetProcAddress(module, c"PowerGetUserConfiguredACPowerMode".as_ptr().cast());
            let mut guid = GUID::default();
            let result = address.map(|entry| {
                let get = std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(*mut GUID) -> u32,
                >(entry);
                get(&mut guid)
            });
            FreeLibrary(module);
            (result, from_guid(guid))
        };
        match code {
            (Some(0), guid) => [
                AcPowerMode::Efficiency,
                AcPowerMode::Balanced,
                AcPowerMode::Performance,
            ]
            .into_iter()
            .find(|mode| mode.guid() == guid.0)
            .ok_or(PlatformError::InvalidValue),
            (Some(code), _) => Err(error(code)),
            (None, _) => Err(PlatformError::Unavailable),
        }
    }
}

pub(super) fn details(platform: &mut impl Power) -> Result<PowerDetails> {
    let scheme = platform.active_scheme()?;
    let mut ac_cpu_max = 0u32;
    // SAFETY: fixed documented GUIDs and a writable DWORD output buffer.
    let code = unsafe {
        PowerReadACValueIndex(
            null_mut(),
            &to_guid(scheme),
            &CPU_SUBGROUP,
            &MAX_CPU,
            &mut ac_cpu_max,
        )
    };
    // Recheck scheme identity after collecting details; discard a racing scan.
    let ac_mode = if scheme == PowerScheme::BALANCED {
        platform.configured_ac_mode().ok().map(|mode| match mode {
            AcPowerMode::Efficiency => PowerMode::BestEfficiency,
            AcPowerMode::Balanced => PowerMode::Balanced,
            AcPowerMode::Performance => PowerMode::BestPerformance,
        })
    } else {
        None
    };
    if platform.active_scheme()? != scheme {
        return Err(PlatformError::Unavailable);
    }
    Ok(PowerDetails {
        plan: Some(match scheme {
            PowerScheme::BALANCED => PowerPlan::Balanced,
            PowerScheme::HIGH_PERFORMANCE => PowerPlan::HighPerformance,
            SAVER => PowerPlan::Saver,
            _ => PowerPlan::Custom,
        }),
        ac_mode,
        ac_cpu_max_percent: (code == 0 && ac_cpu_max <= 100).then_some(ac_cpu_max as u8),
    })
}
