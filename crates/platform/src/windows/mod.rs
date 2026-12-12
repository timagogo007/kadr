//! Windows native backend. Keep handles, untrusted OS data and unsafe FFI here.
mod events;
mod icmp;
mod identity;
pub use identity::InteractiveUser;
mod power;
mod private_store;
pub use private_store::PrivateStore;
mod system;
pub use system::{supports_desktop, supports_windows_x64};

use crate::*;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_NOT_SUPPORTED, ERROR_PRIVILEGE_NOT_HELD, GetLastError, LocalFree,
};

#[derive(Default)]
pub struct WindowsPlatform<'store> {
    user: Option<&'store InteractiveUser>,
}

impl<'store> WindowsPlatform<'store> {
    pub fn for_locked_user(store: &'store PrivateStore) -> Result<Self> {
        let user = store.user();
        user.verify()?;
        Ok(Self { user: Some(user) })
    }

    fn require_user(&self) -> Result<()> {
        if !supports_desktop() {
            return Err(PlatformError::Unavailable);
        }
        self.user.ok_or(PlatformError::AccessDenied)?.verify()
    }
}

fn error(code: u32) -> PlatformError {
    match code {
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD => PlatformError::AccessDenied,
        ERROR_NOT_SUPPORTED => PlatformError::Unavailable,
        other => PlatformError::Io(format!("Win32 {other}")),
    }
}

fn last_error() -> PlatformError {
    // SAFETY: reads this thread's Win32 error value.
    error(unsafe { GetLastError() })
}

fn status(code: u32) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(error(code)) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct LocalAlloc<T>(*mut T);
impl<T> Drop for LocalAlloc<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: acquired from a documented LocalFree-owned out parameter.
            unsafe { LocalFree(self.0.cast()) };
        }
    }
}

impl Registry for WindowsPlatform<'_> {
    fn registry_value(&mut self, _: &RegistryKey) -> Result<Option<RegistryValue>> {
        Err(PlatformError::Unavailable)
    }
    fn set_registry_value(&mut self, _: &RegistryKey, _: Option<&RegistryValue>) -> Result<()> {
        Err(PlatformError::Unavailable)
    }
}
impl Files for WindowsPlatform<'_> {
    fn file(&mut self, _: FileId) -> Result<Option<FileValue>> {
        Err(PlatformError::Unavailable)
    }
    fn file_read_only(&mut self, _: FileId) -> Result<Option<bool>> {
        Err(PlatformError::Unavailable)
    }
    fn set_file_read_only(&mut self, _: FileId, _: bool) -> Result<()> {
        Err(PlatformError::Unavailable)
    }
}
impl GpuDriver for WindowsPlatform<'_> {
    fn adapters(&mut self) -> Result<Vec<GpuAdapter>> {
        Err(PlatformError::Unavailable)
    }
}
impl Devices for WindowsPlatform<'_> {
    fn memory_modules(&mut self) -> Result<Vec<MemoryModule>> {
        Err(PlatformError::Unavailable)
    }
}
impl NetAdapters for WindowsPlatform<'_> {
    fn links(&mut self) -> Result<Vec<NetLink>> {
        Err(PlatformError::Unavailable)
    }
}
impl Bcd for WindowsPlatform<'_> {
    fn timer_override(&mut self, _: BcdTimer) -> Result<Option<bool>> {
        Err(PlatformError::Unavailable)
    }
}
impl OptionalFeatures for WindowsPlatform<'_> {
    fn enabled(&mut self, _: OptionalFeature) -> Result<bool> {
        Err(PlatformError::Unavailable)
    }
}

impl DiagnosticSettings for WindowsPlatform<'_> {
    fn windows_settings(&mut self) -> Result<WindowsSettings> {
        let saver = match system::power_status()?.SystemStatusFlag {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        Ok(WindowsSettings {
            saver,
            ..Default::default()
        })
    }
    fn power_details(&mut self) -> Result<PowerDetails> {
        power::details(self)
    }
    fn background(&mut self) -> Result<Background> {
        Err(PlatformError::Unavailable)
    }
    fn game(&mut self) -> Result<Game> {
        Err(PlatformError::Unavailable)
    }
    fn security(&mut self) -> Result<TournamentSecurity> {
        Err(PlatformError::Unavailable)
    }
    fn optimizer_residue(&mut self) -> Result<OptimizerResidue> {
        Err(PlatformError::Unavailable)
    }
}

/// Presentation only, not a system-setting write. This is also usable from a
/// GUI-subsystem executable that has no console to write errors to.
pub fn show_startup_error(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    // SAFETY: both strings are NUL-terminated and live for the synchronous call.
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            wide("Kadr").as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}
