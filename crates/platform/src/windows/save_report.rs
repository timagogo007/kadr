//! A native Save As dialog; an IPC caller never chooses a filesystem path.
use super::{private_store::pin_ancestors, wide};
use crate::{PlatformError, Result};
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::Write,
    mem::size_of,
    os::windows::ffi::OsStringExt,
    path::{Component, PathBuf},
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_ENABLESIZING, OFN_EXPLORER,
    OFN_NOCHANGEDIR, OFN_NODEREFERENCELINKS, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

pub fn save_report(owner: isize, title: &str, content: &[u8]) -> Result<bool> {
    let mut filename = vec![0u16; 32768];
    let suggestion = wide("kadr-report.txt");
    filename[..suggestion.len()].copy_from_slice(&suggestion);
    let title = wide(title);
    let extension = wide("txt");
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFile: filename.as_mut_ptr(),
        nMaxFile: filename.len() as u32,
        lpstrDefExt: extension.as_ptr(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_ENABLESIZING
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_NODEREFERENCELINKS
            | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    // SAFETY: the owner is the live Tauri window; buffers remain live while the
    // synchronous native dialog is open. There are no user-supplied callbacks.
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        // SAFETY: retrieves extended error immediately after GetSaveFileNameW.
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(false)
        } else {
            Err(PlatformError::Unavailable)
        };
    }
    let end = filename
        .iter()
        .position(|&c| c == 0)
        .ok_or(PlatformError::InvalidValue)?;
    let path = PathBuf::from(OsString::from_wide(&filename[..end]));
    let parent = path.parent().ok_or(PlatformError::InvalidValue)?;
    let _pinned = pin_ancestors(parent)?;
    let Some(Component::Normal(last)) = path.components().next_back() else {
        return Err(PlatformError::InvalidValue);
    };
    let name = last.to_string_lossy();
    let device = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    // Windows DOS device aliases can be recognized even with a .txt suffix.
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|index| {
            matches!(
                index,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if reserved
        || name.contains(':')
        || name.ends_with(['.', ' '])
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("txt"))
    {
        return Err(PlatformError::InvalidValue);
    }
    // Refuse all existing files, including links. No caller controls file type,
    // executable content, or an overwrite switch.
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| PlatformError::Unavailable)?;
    file.write_all(content)
        .and_then(|_| file.sync_all())
        .map_err(|_| PlatformError::Unavailable)?;
    Ok(true)
}
