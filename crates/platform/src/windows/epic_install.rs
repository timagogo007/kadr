//! Resolve a DRS lookup key from Epic's local manifests. Nothing is launched.
use super::private_store::{known_folder, pin_ancestors, require_acl_volume, try_existing};
use crate::{PlatformError, Result};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Read,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::{Component, Path, Prefix},
};
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, GetDriveTypeW,
        GetFileInformationByHandle,
    },
    System::WindowsProgramming::DRIVE_FIXED,
    UI::Shell::FOLDERID_ProgramData,
};

pub(super) const SHIPPING: &str = "fortniteclient-win64-shipping.exe";
const BINARY: &str = r"FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe";
const MAX_MANIFEST: u64 = 512 * 1024;
const MAX_FILES: usize = 512;
const TOTAL_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Item {
    app_name: String,
    install_location: String,
    #[serde(default)]
    b_is_incomplete_install: bool,
}

pub(super) struct Install {
    pub path: String,
    _pins: Vec<File>,
}

pub(super) fn locate() -> Result<Install> {
    let manifests =
        known_folder(&FOLDERID_ProgramData)?.join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let mut pins = pin_local(&manifests)?;
    let location = find_manifest(&manifests, &mut pins)?;
    let binary = Path::new(&location).join(BINARY);
    pins.extend(pin_local(
        binary.parent().ok_or(PlatformError::InvalidValue)?,
    )?);
    let exe = open_single_link(&binary, FILE_READ_ATTRIBUTES)?;
    pins.push(exe);
    Ok(Install {
        path: binary
            .to_str()
            .ok_or(PlatformError::InvalidValue)?
            .replace('\\', "/"),
        _pins: pins,
    })
}

fn pin_local(path: &Path) -> Result<Vec<File>> {
    // Reject relative, device, network, and mapped/non-fixed drives before IO.
    let checked = path.to_str().ok_or(PlatformError::InvalidValue)?;
    let root = match path.components().next() {
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_)) && path.has_root() =>
        {
            prefix
                .as_os_str()
                .encode_wide()
                .chain([u16::from(b'\\'), 0])
                .collect::<Vec<_>>()
        }
        _ => return Err(PlatformError::InvalidValue),
    };
    if checked.len() > 1_900
        || checked.chars().any(char::is_control)
        || checked.split(['\\', '/']).any(|p| p == "." || p == "..")
    {
        return Err(PlatformError::InvalidValue);
    }
    // SAFETY: valid NUL-terminated DOS volume root.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return Err(PlatformError::Unavailable);
    }
    let handles = pin_ancestors(path)?;
    require_acl_volume(handles.last().ok_or(PlatformError::Unavailable)?)?;
    Ok(handles)
}

fn find_manifest(manifests: &Path, pins: &mut Vec<File>) -> Result<String> {
    let mut count = 0;
    let mut budget = TOTAL_LIMIT;
    let mut location = None;
    for entry in fs::read_dir(manifests).map_err(|_| PlatformError::Unavailable)? {
        count += 1;
        if count > MAX_FILES {
            return Err(PlatformError::Unavailable);
        }
        let path = entry.map_err(|_| PlatformError::Unavailable)?.path();
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("item"))
        {
            continue;
        }
        let mut file = open_single_link(&path, GENERIC_READ)?;
        let max = MAX_MANIFEST.min(budget);
        let mut bytes = Vec::new();
        (&mut file)
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| PlatformError::Unavailable)?;
        let size = bytes.len() as u64;
        if size > max {
            return Err(PlatformError::InvalidValue);
        }
        budget -= size;
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
        let item: Item = serde_json::from_slice(bytes).map_err(|_| PlatformError::InvalidValue)?;
        if item.app_name == "Fortnite" && !item.b_is_incomplete_install {
            if location.replace(item.install_location).is_some() {
                return Err(PlatformError::Unavailable);
            }
            pins.push(file);
        }
    }
    location.ok_or(PlatformError::Unavailable)
}

fn open_single_link(path: &Path, access: u32) -> Result<File> {
    let file =
        try_existing(path, access, FILE_SHARE_READ, false)?.ok_or(PlatformError::Unavailable)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: valid file handle and initialized writable output.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return Err(PlatformError::Unavailable);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_one_complete_fortnite_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.item");
        fs::write(
            &other,
            r#"{"AppName":"Other","InstallLocation":"C:/Other"}"#,
        )
        .unwrap();
        assert!(find_manifest(dir.path(), &mut Vec::new()).is_err());
        let valid = r#"{"AppName":"Fortnite","InstallLocation":"D:/Epic Games/Fortnite"}"#;
        fs::write(dir.path().join("game.item"), valid).unwrap();
        assert_eq!(
            find_manifest(dir.path(), &mut Vec::new()).unwrap(),
            "D:/Epic Games/Fortnite"
        );
        fs::write(dir.path().join("second.item"), valid).unwrap();
        assert!(find_manifest(dir.path(), &mut Vec::new()).is_err());
    }
}
