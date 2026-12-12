//! Bind writes to the same SID as the current active console desktop. Never
//! assume that the elevated process identity is the signed-in player's identity.
use super::last_error;
use crate::{PlatformError, Result};
use std::{mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, GetLastError, HANDLE},
    Security::{GetLengthSid, GetTokenInformation, IsValidSid, TOKEN_QUERY, TOKEN_USER, TokenUser},
    System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId},
};

#[derive(Eq, PartialEq)]
pub struct InteractiveUser {
    sid: Vec<u8>,
    session: u32,
}

impl InteractiveUser {
    /// Decline absent desktops, remote sessions and elevation with another account.
    pub fn current() -> Result<Self> {
        // SAFETY: these Win32 calls return scalar current process/session identifiers.
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        if session == u32::MAX
            || session == 0
            || process_session(unsafe { GetCurrentProcessId() })? != session
        {
            return Err(PlatformError::Unavailable);
        }
        // SAFETY: the shell window is not owned by us. Only query its owner PID.
        let shell = unsafe { GetShellWindow() };
        if shell.is_null() {
            return Err(PlatformError::Unavailable);
        }
        let mut pid = 0;
        if unsafe { GetWindowThreadProcessId(shell, &mut pid) } == 0
            || pid == 0
            || process_session(pid)? != session
        {
            return Err(PlatformError::Unavailable);
        }
        // SAFETY: request only metadata access to the desktop shell, not the game.
        let shell_process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if shell_process.is_null() {
            return Err(last_error());
        }
        let shell_process = Handle(shell_process);
        let sid = process_sid(shell_process.0)?;
        // SAFETY: process pseudo-handle is valid and does not require CloseHandle.
        if sid != process_sid(unsafe { GetCurrentProcess() })? {
            return Err(PlatformError::AccessDenied);
        }
        // SAFETY: reject a session/shell switch during observation.
        if unsafe { WTSGetActiveConsoleSessionId() } != session
            || unsafe { GetShellWindow() } != shell
        {
            return Err(PlatformError::Unavailable);
        }
        Ok(Self { sid, session })
    }

    pub(super) fn verify(&self) -> Result<()> {
        if self == &Self::current()? {
            Ok(())
        } else {
            Err(PlatformError::AccessDenied)
        }
    }

    #[cfg(test)]
    pub(super) fn test_only() -> Self {
        Self {
            sid: vec![1, 1, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0],
            session: 0,
        }
    }

    pub(super) fn sid_string(&self) -> Result<String> {
        use std::fmt::Write;
        let header = self.sid.get(..8).ok_or(PlatformError::InvalidValue)?;
        let authority = u64::from_be_bytes([
            0, 0, header[2], header[3], header[4], header[5], header[6], header[7],
        ]);
        let mut key = format!("S-{}-{authority}", header[0]);
        let (parts, tail) = self.sid[8..].as_chunks::<4>();
        if !tail.is_empty() || parts.len() != usize::from(header[1]) {
            return Err(PlatformError::InvalidValue);
        }
        for part in parts {
            let value = u32::from_le_bytes(*part);
            write!(key, "-{value}").map_err(|_| PlatformError::InvalidValue)?;
        }
        Ok(key)
    }

    pub(super) fn storage_key(&self) -> Result<String> {
        Ok(format!("user-{}", self.sid_string()?))
    }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: handle came from a successful OpenProcess/OpenProcessToken.
        unsafe { CloseHandle(self.0) };
    }
}
fn process_session(pid: u32) -> Result<u32> {
    let mut session = 0;
    // SAFETY: the API writes one DWORD; no process rights are requested.
    if unsafe { ProcessIdToSessionId(pid, &mut session) } == 0 {
        return Err(last_error());
    }
    Ok(session)
}

fn process_sid(process: HANDLE) -> Result<Vec<u8>> {
    let mut token = null_mut();
    // SAFETY: valid process/pseudo-handle, writable handle parameter.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(last_error());
    }
    let token = Handle(token);
    let mut bytes = 0;
    // SAFETY: documented zero-capacity size probe for TokenUser information.
    if unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut bytes) } != 0
        || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER
        || !(size_of::<TOKEN_USER>()..=1024).contains(&(bytes as usize))
    {
        return Err(PlatformError::InvalidValue);
    }
    let capacity = bytes;
    let mut storage = vec![0u64; (bytes as usize).div_ceil(size_of::<u64>())];
    // SAFETY: aligned storage is at least bytes long and token is valid.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            storage.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        )
    } == 0
    {
        return Err(last_error());
    }
    if bytes > capacity || (bytes as usize) < size_of::<TOKEN_USER>() {
        return Err(PlatformError::InvalidValue);
    }
    // SAFETY: successful TokenUser result initializes the header. The API places
    // the SID in the same result allocation; verify its bounds before use.
    let sid = unsafe { (*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let offset = (sid as usize)
        .checked_sub(storage.as_ptr() as usize)
        .ok_or(PlatformError::InvalidValue)?;
    if offset < size_of::<TOKEN_USER>() || offset > bytes as usize - 8 {
        return Err(PlatformError::InvalidValue);
    }
    // SID revision and number of sub-authorities occupy the first two bytes.
    let subauthorities = usize::from(unsafe { *sid.cast::<u8>().add(1) });
    let length = 8 + 4 * subauthorities;
    if offset + length > bytes as usize
        || unsafe { IsValidSid(sid) } == 0
        || unsafe { GetLengthSid(sid) } as usize != length
    {
        return Err(PlatformError::InvalidValue);
    }
    // SAFETY: complete validated SID is wholly within storage.
    Ok(unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), length) }.to_vec())
}
