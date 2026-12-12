//! Diagnostic-only access to the Epic-documented configuration location.
use super::{
    InteractiveUser, WindowsPlatform, last_error,
    private_store::{known_folder, pin_ancestors, require_acl_volume, try_existing},
};
use crate::{FileId, FileValue, Files, PlatformError, Result};
use std::{fs::File, io::Read, os::windows::io::AsRawHandle, path::Path};
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_READONLY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        GetFileInformationByHandle,
    },
    UI::Shell::FOLDERID_LocalAppData,
};

const LIMIT: u64 = 1024 * 1024;

fn open_at(local: &Path, content: bool) -> Result<Option<(File, bool)>> {
    let parent = local.join(r"FortniteGame\Saved\Config\WindowsClient");
    let pinned = match pin_ancestors(&parent) {
        Ok(pinned) => pinned,
        Err(PlatformError::Unavailable) => return Ok(None),
        Err(e) => return Err(e),
    };
    require_acl_volume(pinned.last().ok_or(PlatformError::Unavailable)?)?;
    let access = if content {
        GENERIC_READ
    } else {
        FILE_READ_ATTRIBUTES
    };
    let Some(file) = try_existing(
        &parent.join("GameUserSettings.ini"),
        access,
        FILE_SHARE_READ,
        false,
    )?
    else {
        return Ok(None);
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live ordinary-file handle and writable metadata output.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(last_error());
    }
    if info.dwFileAttributes & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
        || info.nNumberOfLinks != 1
    {
        return Err(PlatformError::AccessDenied);
    }
    if content && ((u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow)) > LIMIT {
        return Err(PlatformError::InvalidValue);
    }
    Ok(Some((
        file,
        info.dwFileAttributes & FILE_ATTRIBUTE_READONLY != 0,
    )))
}

fn open(id: FileId, content: bool) -> Result<Option<(File, bool)>> {
    match id {
        FileId::FortniteUserSettings => {
            let user = InteractiveUser::current()?;
            let local = known_folder(&FOLDERID_LocalAppData)?;
            let file = open_at(&local, content)?;
            user.verify()?;
            Ok(file)
        }
    }
}

impl Files for WindowsPlatform<'_> {
    fn file(&mut self, id: FileId) -> Result<Option<FileValue>> {
        let Some((file, read_only)) = open(id, true)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| PlatformError::Io("read game configuration".into()))?;
        if bytes.len() as u64 > LIMIT {
            return Err(PlatformError::InvalidValue);
        }
        Ok(Some(FileValue { bytes, read_only }))
    }
    fn file_read_only(&mut self, id: FileId) -> Result<Option<bool>> {
        Ok(open(id, false)?.map(|(_, read_only)| read_only))
    }
    fn check_file_read_only_write(&mut self, _: FileId) -> Result<()> {
        Err(PlatformError::Unavailable)
    }
    fn set_file_read_only(&mut self, _: FileId, _: bool) -> Result<()> {
        // A path alone is not enough for restart-safe undo of a replaced file.
        Err(PlatformError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn opens_only_ordinary_single_link_configuration_files() {
        let tmp = tempfile::tempdir().expect("test directory");
        assert!(open_at(tmp.path(), true).expect("absent").is_none());
        let dir = tmp.path().join(r"FortniteGame\Saved\Config\WindowsClient");
        fs::create_dir_all(&dir).expect("fixture directory");
        let file = dir.join("GameUserSettings.ini");
        fs::write(&file, b"[Fixture]\r\nVSync=False\r\n").expect("fixture");
        let (mut handle, readonly) = open_at(tmp.path(), true)
            .expect("open INI")
            .expect("fixture is present");
        assert!(!readonly);
        let mut bytes = Vec::new();
        handle.read_to_end(&mut bytes).expect("read INI");
        assert_eq!(bytes, b"[Fixture]\r\nVSync=False\r\n");
        drop(handle);
        fs::hard_link(&file, dir.join("alias.ini")).expect("create fixture hardlink");
        assert!(matches!(
            open_at(tmp.path(), false),
            Err(PlatformError::AccessDenied)
        ));
    }
}
