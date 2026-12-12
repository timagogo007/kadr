use super::{WindowsPlatform, last_error};
use crate::*;
use std::{
    mem::size_of,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_FILES, FILETIME, GetLastError,
        HANDLE, INVALID_HANDLE_VALUE,
    },
    Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_MIRRORING_DRIVER,
        DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW,
        EnumDisplaySettingsW,
    },
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumePathNameW},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        SystemInformation::{
            GetLogicalProcessorInformationEx, GetPhysicallyInstalledSystemMemory,
            GetSystemWindowsDirectoryW, GetTickCount64, GlobalMemoryStatusEx,
            IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_UNKNOWN, MEMORYSTATUSEX,
            RelationProcessorCore,
        },
        Threading::{
            ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess, GetSystemTimes,
            IsWow64Process2,
        },
    },
};

pub fn supports_windows_x64() -> bool {
    let mut process = 0;
    let mut native = 0;
    // SAFETY: pseudo-handle refers to this process; outputs are writable.
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) } != 0;
    ok && cfg!(target_arch = "x86_64")
        && native == IMAGE_FILE_MACHINE_AMD64
        && process == IMAGE_FILE_MACHINE_UNKNOWN
        && windows_version::OsVersion::current().build >= 22000
}

pub fn supports_desktop() -> bool {
    supports_windows_x64() && !windows_version::is_server()
}

pub(super) fn power_status() -> Result<SYSTEM_POWER_STATUS> {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: valid output structure of the required type.
    if unsafe { GetSystemPowerStatus(&mut power) } == 0 {
        return Err(last_error());
    }
    Ok(power)
}

fn logical_processors() -> u32 {
    // SAFETY: scalar selector asks for the total across all processor groups.
    unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }
}

fn physical_cores() -> Option<u16> {
    let mut len = 0;
    // SAFETY: documented size probe. The null buffer is paired with length zero.
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, null_mut(), &mut len) } != 0
        || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER
        || len == 0
        || len > 1024 * 1024
    {
        return None;
    }
    let capacity = len;
    let mut storage = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
    // SAFETY: the allocation is aligned and covers len bytes.
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            storage.as_mut_ptr().cast(),
            &mut len,
        )
    } == 0
        || len > capacity
    {
        return None;
    }
    // SAFETY: u8 permits any bit pattern and len is within the initialized storage.
    let mut bytes =
        unsafe { std::slice::from_raw_parts(storage.as_ptr().cast::<u8>(), len as usize) };
    let mut count = 0u16;
    // The variable-length records begin with the relationship and record size DWORDs.
    while !bytes.is_empty() {
        if i32::from_ne_bytes(bytes.get(..4)?.try_into().ok()?) != RelationProcessorCore {
            return None;
        }
        let length = u32::from_ne_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
        if length <= 8 || length > bytes.len() {
            return None;
        }
        bytes = &bytes[length..];
        count = count.checked_add(1)?;
    }
    (count > 0).then_some(count)
}

impl SystemInfo for WindowsPlatform<'_> {
    fn system(&mut self) -> Result<SystemSnapshot> {
        let mut installed_kib = 0;
        // SAFETY: writable u64 receiving the SMBIOS physical memory total.
        let installed_ram_bytes =
            (unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kib) } != 0)
                .then(|| installed_kib.checked_mul(1024))
                .flatten();
        let source = power_status()
            .ok()
            .and_then(|power| match power.ACLineStatus {
                0 => Some(AcSource::Battery),
                1 => Some(AcSource::Ac),
                _ => None,
            });
        let logical = logical_processors();
        Ok(SystemSnapshot {
            windows_build: Some(windows_version::OsVersion::current().build)
                .filter(|build| *build > 0),
            physical_cores: physical_cores(),
            logical_processors: u16::try_from(logical).ok().filter(|count| *count > 0),
            installed_ram_bytes,
            // SAFETY: takes no parameters and returns monotonic milliseconds since boot.
            uptime_seconds: Some(unsafe { GetTickCount64() } / 1000),
            source,
            ..Default::default()
        })
    }
}

struct SnapshotHandle(HANDLE);
impl Drop for SnapshotHandle {
    fn drop(&mut self) {
        // SAFETY: owned successful Toolhelp snapshot, not a process handle.
        unsafe { CloseHandle(self.0) };
    }
}

fn visit_process_names(mut visit: impl FnMut(&[u16]) -> bool) -> Result<()> {
    // SAFETY: process-list snapshot only; no process is opened or modified.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(last_error());
    }
    let snapshot = SnapshotHandle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: live snapshot and correctly sized output structure.
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return Err(last_error());
    }
    loop {
        let length = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .ok_or(PlatformError::InvalidValue)?;
        if visit(&entry.szExeFile[..length]) {
            return Ok(());
        }
        // SAFETY: same valid snapshot and live output buffer.
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            // SAFETY: check whether enumeration ended normally rather than failing.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NO_MORE_FILES {
                Ok(())
            } else {
                Err(super::error(code))
            };
        }
    }
}

impl Processes for WindowsPlatform<'_> {
    fn fortnite_running(&mut self) -> Result<bool> {
        let mut found = false;
        visit_process_names(|name| {
            // Shipping variants can have a suffix. Do not open any process.
            found = String::from_utf16_lossy(name)
                .to_ascii_lowercase()
                .starts_with("fortniteclient-win64-shipping");
            found
        })?;
        Ok(found)
    }
}

fn times() -> Result<(u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: output pointers reference three distinct live FILETIMEs.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return Err(last_error());
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Ok((
        ticks(idle),
        ticks(kernel)
            .checked_add(ticks(user))
            .ok_or(PlatformError::InvalidValue)?,
    ))
}

impl PerfCounters for WindowsPlatform<'_> {
    fn idle_sample(&mut self, seconds: u8) -> Result<Utilization> {
        if !(1..=5).contains(&seconds) {
            return Err(PlatformError::InvalidValue);
        }
        if self.fortnite_running()? {
            return Err(PlatformError::GameRunning);
        }
        // GetSystemTimes aggregates a single processor group on >64 logical CPUs.
        let before = (1..=64)
            .contains(&logical_processors())
            .then(times)
            .transpose()?;
        std::thread::sleep(Duration::from_secs(u64::from(seconds)));
        if self.fortnite_running()? {
            return Err(PlatformError::GameRunning);
        }
        let cpu_percent = if let Some((idle_before, total_before)) = before {
            let (idle_now, total_now) = times()?;
            idle_now
                .checked_sub(idle_before)
                .zip(total_now.checked_sub(total_before))
                .filter(|&(idle, total)| total != 0 && idle <= total)
                .map(|(idle, total)| ((u128::from(total - idle) * 100) / u128::from(total)) as u8)
        } else {
            None
        };
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: initialized size and writable structure; validate the percentage.
        let memory_percent = (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0
            && mem.dwMemoryLoad <= 100)
            .then_some(mem.dwMemoryLoad as u8);
        Ok(Utilization {
            cpu_percent,
            memory_percent,
            processes: Vec::new(),
        })
    }
}

impl Storage for WindowsPlatform<'_> {
    fn volumes(&mut self) -> Result<Vec<Volume>> {
        let mut directory = [0u16; 260];
        // SAFETY: fixed output array and capacity in WCHARs.
        let len =
            unsafe { GetSystemWindowsDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
        if len == 0 || len as usize >= directory.len() {
            return Err(PlatformError::Unavailable);
        }
        let mut root = [0u16; 260];
        // SAFETY: GetSystemWindowsDirectoryW returned a terminated path.
        if unsafe { GetVolumePathNameW(directory.as_ptr(), root.as_mut_ptr(), root.len() as u32) }
            == 0
        {
            return Err(last_error());
        }
        let mut caller_free = 0;
        let mut caller_total = 0;
        // SAFETY: terminated root and valid outputs. Use the same quota scope for both figures.
        if unsafe {
            GetDiskFreeSpaceExW(
                root.as_ptr(),
                &mut caller_free,
                &mut caller_total,
                null_mut(),
            )
        } == 0
        {
            return Err(last_error());
        }
        if caller_total == 0 || caller_free > caller_total {
            return Err(PlatformError::InvalidValue);
        }
        Ok(vec![Volume {
            total_bytes: Some(caller_total),
            free_bytes: Some(caller_free),
            is_system: true,
            ..Default::default()
        }])
    }
}

fn display_mode(device: &DISPLAY_DEVICEW, mode: u32) -> Option<DEVMODEW> {
    let mut info = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: device name from a successful EnumDisplayDevices call; valid mode buffer.
    (unsafe { EnumDisplaySettingsW(device.DeviceName.as_ptr(), mode, &mut info) } != 0)
        .then_some(info)
}

fn rate(mode: &DEVMODEW) -> Option<u32> {
    // Windows reserves 0/1 for the default hardware refresh, not measured Hz.
    (mode.dmDisplayFrequency > 1)
        .then(|| mode.dmDisplayFrequency.checked_mul(1000))
        .flatten()
}

impl Display for WindowsPlatform<'_> {
    fn refresh_rates(&mut self) -> Result<Vec<DisplayRefresh>> {
        let mut result = Vec::new();
        for index in 0..128 {
            let mut device = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            // SAFETY: null device enumerates desktop adapters; valid output structure.
            if unsafe { EnumDisplayDevicesW(null(), index, &mut device, 0) } == 0 {
                return if result.is_empty() {
                    Err(PlatformError::Unavailable)
                } else {
                    Ok(result)
                };
            }
            if device.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0
                || device.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0
            {
                continue;
            }
            let mut out = DisplayRefresh {
                primary: device.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
                ..Default::default()
            };
            if let Some(mode) = display_mode(&device, ENUM_CURRENT_SETTINGS) {
                out.current_millihz = rate(&mode);
                if mode.dmPelsWidth != 0 && mode.dmPelsHeight != 0 {
                    out.current_resolution = Some(Resolution {
                        width: mode.dmPelsWidth,
                        height: mode.dmPelsHeight,
                    });
                    let mut max = None;
                    for index in 0..4096 {
                        let Some(candidate) = display_mode(&device, index) else {
                            out.max_at_current_resolution_millihz = max;
                            break;
                        };
                        if candidate.dmPelsWidth == mode.dmPelsWidth
                            && candidate.dmPelsHeight == mode.dmPelsHeight
                            && candidate.dmBitsPerPel == mode.dmBitsPerPel
                            && let Some(rate) = rate(&candidate)
                        {
                            max = Some(max.map_or(rate, |previous: u32| previous.max(rate)));
                        }
                    }
                }
            }
            // GDI cannot prove DRR is disabled or which output in a clone group is used.
            result.push(out);
        }
        Err(PlatformError::InvalidValue)
    }
}
