//! Query-only tournament prerequisites. Do not acquire firmware privileges,
//! infer readiness from version, issue TPM commands, or modify any setting.
use super::wide;
use crate::{TournamentSecurity, Tpm};
use std::mem::size_of;
use windows_sys::Win32::{
    Foundation::TBS_E_TPM_NOT_FOUND,
    System::{
        SystemInformation::{FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType},
        TpmBaseServices::{
            TBS_SUCCESS, TPM_DEVICE_INFO, TPM_VERSION_12, TPM_VERSION_20, Tbsi_GetDeviceInfo,
        },
        WindowsProgramming::GetFirmwareEnvironmentVariableW,
    },
};

pub(super) fn read() -> TournamentSecurity {
    TournamentSecurity {
        secure_boot: secure_boot(),
        tpm: tpm(),
        iommu: None,
    }
}

fn tpm() -> Option<Tpm> {
    let mut info = TPM_DEVICE_INFO::default();
    // SAFETY: output buffer is a writable, correctly aligned TPM_DEVICE_INFO.
    let result =
        unsafe { Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut info).cast()) };
    match result {
        TBS_SUCCESS if info.tpmVersion == TPM_VERSION_12 => Some(Tpm::Earlier),
        TBS_SUCCESS if info.tpmVersion == TPM_VERSION_20 => Some(Tpm::Present2),
        result if result == TBS_E_TPM_NOT_FOUND as u32 => Some(Tpm::Absent),
        _ => None,
    }
}

fn secure_boot() -> Option<bool> {
    let mut firmware = 0;
    // SAFETY: writable firmware type output.
    if unsafe { GetFirmwareType(&mut firmware) } == 0 {
        return None;
    }
    if firmware == FirmwareTypeBios {
        return Some(false);
    }
    if firmware != FirmwareTypeUefi {
        return None;
    }
    let mut flag: u8 = 0;
    // SAFETY: documented UEFI global variable and exactly one writable byte.
    // Some installations do not have the required privilege enabled; unknown.
    let len = unsafe {
        GetFirmwareEnvironmentVariableW(
            wide("SecureBoot").as_ptr(),
            wide("{8be4df61-93ca-11d2-aa0d-00e098032b8c}").as_ptr(),
            (&raw mut flag).cast(),
            1,
        )
    };
    match (len, flag) {
        (1, 0) => Some(false),
        (1, 1) => Some(true),
        _ => None,
    }
}
