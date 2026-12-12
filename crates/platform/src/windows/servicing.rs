//! Fixed, local, read-only invocations. Never pass a user-supplied executable,
//! shell command, arguments, or paths to a privileged child process.
use super::{WindowsPlatform, last_error};
use crate::{Bcd, BcdTimer, OptionalFeature, OptionalFeatures, PlatformError, Result};
use std::{
    ffi::OsString,
    io::Read,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
};

fn system_directory() -> Result<PathBuf> {
    let mut buffer = [0u16; 260];
    // SAFETY: buffer is writable and capacity is given in WCHAR units.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 {
        return Err(last_error());
    }
    if len >= buffer.len() {
        return Err(PlatformError::Unavailable);
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

fn query(executable: &'static str, args: &[&'static str], seconds: u64) -> Result<String> {
    let system = system_directory()?;
    let mut child = Command::new(system.join(executable))
        .args(args)
        .current_dir(&system)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| PlatformError::Io(e.kind().to_string()))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(PlatformError::Unavailable);
    };
    let output = std::thread::Builder::new().spawn(move || {
        let mut output = Vec::new();
        stdout
            .take(64 * 1024 + 1)
            .read_to_end(&mut output)
            .map(|_| output)
    });
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while let Ok(ref output) = output {
        if Instant::now() >= deadline {
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => break,
            Ok(Some(_)) if output.is_finished() => break,
            Err(_) => break,
            _ => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    if let Ok(output) = output
        && output.is_finished()
        && matches!(child.try_wait(), Ok(Some(status)) if status.success())
    {
        let bytes = output
            .join()
            .ok()
            .and_then(std::io::Result::ok)
            .ok_or(PlatformError::Unavailable)?;
        if bytes.len() > 64 * 1024 {
            return Err(PlatformError::InvalidValue);
        }
        // Only ASCII field names and values are consumed. Ignore undecodable
        // bytes from unrelated localized headings; no raw output is emitted.
        return Ok(String::from_utf8_lossy(&bytes).into_owned());
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(PlatformError::Unavailable)
}

fn bcd_timer(text: &str, option: BcdTimer) -> Result<Option<bool>> {
    let key = match option {
        BcdTimer::UsePlatformClock => "useplatformclock",
        BcdTimer::UsePlatformTick => "useplatformtick",
        BcdTimer::DisableDynamicTick => "disabledynamictick",
    };
    let mut result = None;
    let mut loader = false;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("identifier") if fields.next() == Some("{current}") => loader = true,
            Some(name) if name.eq_ignore_ascii_case(key) => {
                let value = match fields.next() {
                    Some(value) if value.eq_ignore_ascii_case("yes") => true,
                    Some(value) if value.eq_ignore_ascii_case("no") => false,
                    _ => return Err(PlatformError::Unavailable),
                };
                if result.replace(value).is_some() || fields.next().is_some() {
                    return Err(PlatformError::InvalidValue);
                }
            }
            _ => {}
        }
    }
    // Decline unrecognized/localized output rather than assuming no override.
    if !loader {
        return Err(PlatformError::Unavailable);
    }
    Ok(result)
}

impl Bcd for WindowsPlatform<'_> {
    fn timer_override(&mut self, option: BcdTimer) -> Result<Option<bool>> {
        let text = match &self.bcd_current {
            Some(result) => result.clone()?,
            None => {
                let result = query("bcdedit.exe", &["/enum", "{current}"], 2);
                self.bcd_current = Some(result.clone());
                result?
            }
        };
        bcd_timer(&text, option)
    }
}

fn virtual_machine_platform(text: &str) -> Result<bool> {
    let mut feature = None;
    let mut state = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let slot = match key.trim() {
            "Feature Name" => &mut feature,
            "State" => &mut state,
            _ => continue,
        };
        if slot.replace(value.trim()).is_some() {
            return Err(PlatformError::InvalidValue);
        }
    }
    if feature != Some("VirtualMachinePlatform") {
        return Err(PlatformError::Unavailable);
    }
    match state {
        Some("Enabled") => Ok(true),
        Some("Disabled" | "Disabled with Payload Removed") => Ok(false),
        _ => Err(PlatformError::Unavailable),
    }
}

impl OptionalFeatures for WindowsPlatform<'_> {
    fn enabled(&mut self, feature: OptionalFeature) -> Result<bool> {
        match feature {
            OptionalFeature::VirtualMachinePlatform => virtual_machine_platform(&query(
                "dism.exe",
                &[
                    "/Online",
                    "/English",
                    "/Get-FeatureInfo",
                    "/FeatureName:VirtualMachinePlatform",
                ],
                15,
            )?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unambiguous_bcd_and_dism_results_are_known() {
        use BcdTimer::UsePlatformClock;
        assert_eq!(
            bcd_timer(
                "identifier {current}\nuseplatformclock No\n",
                UsePlatformClock
            ),
            Ok(Some(false))
        );
        assert_eq!(
            bcd_timer("identifier {current}\n", UsePlatformClock),
            Ok(None)
        );
        assert!(
            bcd_timer(
                "identifier {current}\nuseplatformclock Ja\n",
                UsePlatformClock
            )
            .is_err()
        );
        assert!(bcd_timer("Other output\n", UsePlatformClock).is_err());
        assert_eq!(
            virtual_machine_platform("Feature Name : VirtualMachinePlatform\nState : Enabled\n"),
            Ok(true)
        );
        assert!(
            virtual_machine_platform(
                "Feature Name : VirtualMachinePlatform\nState : Enable Pending\n"
            )
            .is_err()
        );
    }
}
