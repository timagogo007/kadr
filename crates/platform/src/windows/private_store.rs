//! Private ProgramData state. Use an atomic creation-time security descriptor,
//! never change permissions on an existing path, and verify that path by handle.
use super::{InteractiveUser, LocalAlloc, error, last_error, status, wide};
use crate::{PlatformError, Result, journal::JournalStore};
use std::{
    ffi::{OsString, c_void},
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
        GENERIC_READ, GENERIC_WRITE, GetLastError, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SE_FILE_OBJECT,
        },
        *,
    },
    Storage::FileSystem::*,
    System::{
        Com::CoTaskMemFree,
        SystemServices::{
            ACCESS_ALLOWED_ACE_TYPE, FILE_PERSISTENT_ACLS, SECURITY_DESCRIPTOR_REVISION,
        },
    },
    UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath},
};
use windows_sys::core::GUID;

const LOCK_NAME: &str = "state.lock";
const SETTINGS_NAME: &str = "settings.json";
const MAX_SETTINGS_BYTES: usize = 4096;
const MAX_RECORD_BYTES: usize = 64 * 1024;
const MAX_RECORDS: usize = 4096;

pub struct PrivateStore {
    root: PathBuf,
    user: InteractiveUser,
    // Holding directory handles without FILE_SHARE_DELETE prevents replacement
    // through rename/delete while locks and journals are in use.
    _pinned: Vec<File>,
    _lock: File,
}

impl PrivateStore {
    pub fn open_existing() -> Result<Option<Self>> {
        Self::open_at(
            &known_folder(&FOLDERID_ProgramData)?,
            InteractiveUser::current()?,
            false,
        )
    }

    pub fn open_or_create() -> Result<Self> {
        Self::open_at(
            &known_folder(&FOLDERID_ProgramData)?,
            InteractiveUser::current()?,
            true,
        )?
        .ok_or(PlatformError::Unavailable)
    }

    pub(super) fn user(&self) -> &InteractiveUser {
        &self.user
    }

    fn open_at(base: &Path, user: InteractiveUser, create: bool) -> Result<Option<Self>> {
        let mut pinned = pin_ancestors(base)?;
        require_acl_volume(pinned.last().ok_or(PlatformError::Unavailable)?)?;
        let root = base.join("Kadr");
        if create {
            create_private_directory(&root)?;
        }
        let Some(dir) = try_existing(
            &root,
            READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            true,
        )?
        else {
            return Ok(None);
        };
        verify_security(&dir, true)?;
        pinned.push(dir);
        let lock_path = root.join(LOCK_NAME);
        let lock = if create {
            match create_private_file(&lock_path) {
                Ok(file) => file,
                Err(e) if matches!(e.raw_os_error(), Some(c) if c == ERROR_FILE_EXISTS as i32 || c == ERROR_ALREADY_EXISTS as i32) => {
                    try_existing(
                        &lock_path,
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        false,
                    )?
                    .ok_or(PlatformError::Unavailable)?
                }
                Err(e) => return Err(io_error(e)),
            }
        } else {
            try_existing(
                &lock_path,
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                false,
            )?
            .ok_or(PlatformError::Unavailable)?
        };
        verify_security(&lock, false)?;
        match lock.try_lock() {
            Ok(()) => {
                let root = root.join(user.storage_key()?);
                if create {
                    create_private_directory(&root)?;
                }
                let Some(dir) = try_existing(
                    &root,
                    READ_CONTROL | FILE_READ_ATTRIBUTES,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    true,
                )?
                else {
                    return Ok(None);
                };
                verify_security(&dir, true)?;
                pinned.push(dir);
                Ok(Some(Self {
                    root,
                    user,
                    _pinned: pinned,
                    _lock: lock,
                }))
            }
            Err(TryLockError::WouldBlock) => Err(PlatformError::SequenceConflict),
            Err(TryLockError::Error(e)) => Err(io_error(e)),
        }
    }

    // The machine-wide preferences file lives beside the pinned writer lock.
    // No caller-provided path is accepted.
    fn settings_path(&self) -> Result<PathBuf> {
        Ok(self
            .root
            .parent()
            .ok_or(PlatformError::Unavailable)?
            .join(SETTINGS_NAME))
    }

    fn open_settings(&self) -> Result<Option<File>> {
        let file = try_existing(&self.settings_path()?, GENERIC_READ, FILE_SHARE_READ, false)?;
        if let Some(file) = &file {
            verify_security(file, false)?;
        }
        Ok(file)
    }

    pub fn read_settings(&self) -> Result<Option<Vec<u8>>> {
        let Some(file) = self.open_settings()? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        file.take((MAX_SETTINGS_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err(PlatformError::InvalidValue);
        }
        Ok(Some(bytes))
    }

    pub fn write_settings(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_SETTINGS_BYTES {
            return Err(PlatformError::InvalidValue);
        }
        // Refuse an unexpected owner, link or reparse point in the private root.
        let replace = self.open_settings()?.is_some();
        let target = self.settings_path()?;
        let mut temp = tempfile::Builder::new()
            .prefix("settings-")
            .make_in(
                target.parent().ok_or(PlatformError::Unavailable)?,
                create_private_file,
            )
            .map_err(io_error)?;
        verify_security(temp.as_file(), false)?;
        temp.as_file_mut().write_all(bytes).map_err(io_error)?;
        temp.as_file_mut().sync_all().map_err(io_error)?;
        let source = temp.into_temp_path();
        let flags = MOVEFILE_WRITE_THROUGH
            | if replace {
                MOVEFILE_REPLACE_EXISTING
            } else {
                0
            };
        // SAFETY: validated local paths inside the pinned and locked private root.
        if unsafe {
            MoveFileExW(
                path_wide(&source).as_ptr(),
                path_wide(&target).as_ptr(),
                flags,
            )
        } == 0
        {
            return Err(last_error());
        }
        Ok(())
    }

    /// The two power policies may have effects outside this journal's SID.
    /// Fail closed if another account has ever initialized its own store.
    pub fn require_single_profile(&self) -> Result<()> {
        let parent = self.root.parent().ok_or(PlatformError::Unavailable)?;
        for entry in fs::read_dir(parent).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            if entry.path() != self.root
                && entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with("user-")
            {
                return Err(PlatformError::Unavailable);
            }
        }
        Ok(())
    }

    pub fn baseline_existing(&self) -> Result<Option<PrivateJournal<'_>>> {
        self.existing_child("baseline")
    }

    pub fn journal(&self) -> Result<PrivateJournal<'_>> {
        self.child("journal")
    }
    pub fn baseline(&self) -> Result<PrivateJournal<'_>> {
        self.child("baseline")
    }

    fn child(&self, name: &str) -> Result<PrivateJournal<'_>> {
        let path = self.root.join(name);
        create_private_directory(&path)?;
        self.open_child(path)
    }

    fn open_child(&self, path: PathBuf) -> Result<PrivateJournal<'_>> {
        let dir = try_existing(
            &path,
            READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            true,
        )?
        .ok_or(PlatformError::Unavailable)?;
        verify_security(&dir, true)?;
        Ok(PrivateJournal {
            path,
            _parent: self,
            _dir: dir,
        })
    }

    /// Open an existing journal without initializing any data or recovering it.
    pub fn journal_existing(&self) -> Result<Option<PrivateJournal<'_>>> {
        self.existing_child("journal")
    }

    fn existing_child(&self, name: &str) -> Result<Option<PrivateJournal<'_>>> {
        let path = self.root.join(name);
        let Some(dir) = try_existing(
            &path,
            READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            true,
        )?
        else {
            return Ok(None);
        };
        verify_security(&dir, true)?;
        Ok(Some(PrivateJournal {
            path,
            _parent: self,
            _dir: dir,
        }))
    }
}

struct TaskAlloc(*mut u16);
impl Drop for TaskAlloc {
    fn drop(&mut self) {
        // SAFETY: pointer was returned by SHGetKnownFolderPath or remains NULL.
        unsafe { CoTaskMemFree(self.0.cast()) };
    }
}

pub(super) fn known_folder(id: &GUID) -> Result<PathBuf> {
    let mut buffer = TaskAlloc(null_mut());
    // SAFETY: known folder GUID, no impersonation, writable PWSTR output.
    let hr = unsafe { SHGetKnownFolderPath(id, 0, null_mut(), &mut buffer.0) };
    if hr < 0 || buffer.0.is_null() {
        return Err(PlatformError::Unavailable);
    }
    // SAFETY: successful API returns a terminated UTF-16 string.
    let len = (0..32768)
        .find(|&i| unsafe { *buffer.0.add(i) } == 0)
        .ok_or(PlatformError::InvalidValue)?;
    let path = OsString::from_wide(unsafe { std::slice::from_raw_parts(buffer.0, len) });
    Ok(PathBuf::from(path))
}

pub(super) fn pin_ancestors(base: &Path) -> Result<Vec<File>> {
    let mut parts = base.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(PlatformError::InvalidValue);
    };
    if !matches!(prefix.kind(), Prefix::Disk(_)) || parts.next() != Some(Component::RootDir) {
        return Err(PlatformError::InvalidValue);
    }
    let mut path = PathBuf::from(prefix.as_os_str());
    path.push("\\");
    let mut pinned = Vec::new();
    for part in parts {
        let Component::Normal(name) = part else {
            return Err(PlatformError::InvalidValue);
        };
        let data: Vec<u16> = name.encode_wide().collect();
        if data.iter().any(|&c| c == 0 || c == u16::from(b':'))
            || data.last().is_some_and(|&c| c == 32 || c == 46)
        {
            return Err(PlatformError::InvalidValue);
        }
        path.push(name);
        let ancestor = try_existing(
            &path,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            true,
        )?
        .ok_or(PlatformError::Unavailable)?;
        pinned.push(ancestor);
    }
    Ok(pinned)
}

pub(super) fn require_acl_volume(file: &File) -> Result<()> {
    // Restrict persistence to local NTFS, rather than assuming another FS has
    // the same path and rename semantics merely because it reports ACL support.
    let mut kind = [0u16; 16];
    let mut flags = 0;
    // SAFETY: local disk handle, optional outputs null, filesystem buffer sized in UTF-16 units.
    if unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            kind.as_mut_ptr(),
            kind.len() as u32,
        )
    } == 0
    {
        return Err(last_error());
    }
    if flags & FILE_PERSISTENT_ACLS == 0 || !kind.starts_with(&wide("NTFS")) {
        return Err(PlatformError::Unavailable);
    }
    Ok(())
}

fn path_wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn create_descriptor(dir: bool) -> Result<LocalAlloc<c_void>> {
    // Owner is the group, never the individual account in the elevated token.
    // Use full-control file ACEs; directories allow this exact ACL to inherit.
    let sddl = if dir {
        "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
    } else {
        "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)"
    };
    let mut out = LocalAlloc(null_mut());
    // SAFETY: SDDL is a constant terminated string and returned buffer is LocalFree-owned.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            SECURITY_DESCRIPTOR_REVISION,
            &mut out.0,
            null_mut(),
        )
    } == 0
    {
        return Err(last_error());
    }
    Ok(out)
}

fn attrs(descriptor: &LocalAlloc<c_void>) -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    }
}

fn create_private_directory(path: &Path) -> Result<()> {
    let desc = create_descriptor(true)?;
    // SAFETY: valid path and initialized attributes; existing directory is not modified.
    if unsafe { CreateDirectoryW(path_wide(path).as_ptr(), &attrs(&desc)) } == 0
        && unsafe { GetLastError() } != ERROR_ALREADY_EXISTS
    {
        return Err(last_error());
    }
    Ok(())
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let desc = create_descriptor(false).map_err(io::Error::other)?;
    // SAFETY: CREATE_NEW cannot open an existing file; security descriptor is live.
    let raw = unsafe {
        CreateFileW(
            path_wide(path).as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &attrs(&desc),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: owned file handle transfers to File.
    Ok(unsafe { File::from_raw_handle(raw) })
}

pub(super) fn try_existing(
    path: &Path,
    access: u32,
    share: u32,
    dir: bool,
) -> Result<Option<File>> {
    // SAFETY: OPEN_EXISTING with OPEN_REPARSE_POINT, no handle inheritance.
    let raw = unsafe {
        CreateFileW(
            path_wide(path).as_ptr(),
            access,
            share,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        return match code {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            _ => Err(error(code)),
        };
    }
    // SAFETY: owned valid file handle and writable metadata output.
    let file = unsafe { File::from_raw_handle(raw) };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileType(raw) } != FILE_TYPE_DISK
        || unsafe { GetFileInformationByHandle(raw, &mut info) } == 0
    {
        return Err(PlatformError::InvalidValue);
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir
        || (!dir && info.nNumberOfLinks != 1)
    {
        return Err(PlatformError::AccessDenied);
    }
    Ok(Some(file))
}

fn sid_is(sid: PSID, kind: WELL_KNOWN_SID_TYPE) -> bool {
    // SAFETY: SID comes from the OS descriptor; wtypes are fixed constants.
    !sid.is_null() && unsafe { IsWellKnownSid(sid, kind) } != 0
}

fn verify_security(file: &File, dir: bool) -> Result<()> {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut security = LocalAlloc(null_mut());
    // SAFETY: owned live handle; returned pointers borrow the LocalFree descriptor.
    status(unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut security.0,
        )
    })?;
    if acl.is_null()
        || security.0.is_null()
        || !(sid_is(owner, WinBuiltinAdministratorsSid) || sid_is(owner, WinLocalSystemSid))
    {
        return Err(PlatformError::AccessDenied);
    }
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: descriptor is present and output scalars are initialized.
    if unsafe { GetSecurityDescriptorControl(security.0, &mut control, &mut revision) } == 0
        || control & SE_DACL_PROTECTED == 0
        || unsafe { (*acl).AceCount } != 2
    {
        return Err(PlatformError::AccessDenied);
    }
    let mut system = false;
    let mut admins = false;
    for n in 0..2 {
        let mut ace = null_mut();
        // SAFETY: valid ACL; GetAce returns a pointer into it.
        if unsafe { GetAce(acl, n, &mut ace) } == 0 || ace.is_null() {
            return Err(PlatformError::AccessDenied);
        }
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        let required_flags = if dir {
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
        } else {
            0
        };
        if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE
            || u32::from(header.AceFlags) != required_flags
            || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
        {
            return Err(PlatformError::AccessDenied);
        }
        // SAFETY: validated a normal allow ACE with enough bytes for its fixed header.
        let allow = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        if allow.Mask != FILE_ALL_ACCESS {
            return Err(PlatformError::AccessDenied);
        }
        let sid = (&raw const allow.SidStart).cast_mut().cast();
        system |= sid_is(sid, WinLocalSystemSid);
        admins |= sid_is(sid, WinBuiltinAdministratorsSid);
    }
    if !system || !admins {
        return Err(PlatformError::AccessDenied);
    }
    Ok(())
}

pub struct PrivateJournal<'store> {
    path: PathBuf,
    _parent: &'store PrivateStore,
    _dir: File,
}

impl PrivateJournal<'_> {
    fn paths(&self) -> Result<Vec<PathBuf>> {
        let mut records = Vec::new();
        for entry in fs::read_dir(&self.path).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let name = entry.file_name();
            let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            let seq = stem
                .parse::<usize>()
                .map_err(|_| PlatformError::SequenceConflict)?;
            if seq >= MAX_RECORDS || name != format!("{seq:020}.json").as_str() {
                return Err(PlatformError::SequenceConflict);
            }
            records.push((seq, entry.path()));
        }
        records.sort_unstable_by_key(|(seq, _)| *seq);
        records
            .into_iter()
            .enumerate()
            .map(|(i, (seq, path))| {
                if i == seq {
                    Ok(path)
                } else {
                    Err(PlatformError::SequenceConflict)
                }
            })
            .collect()
    }
}

impl JournalStore for PrivateJournal<'_> {
    fn reserve_transaction(&self, sequence: usize, future_undo: usize) -> Result<()> {
        if sequence != self.paths()?.len()
            || future_undo >= MAX_RECORDS
            || sequence.saturating_add(2 + future_undo * 2) > MAX_RECORDS
        {
            return Err(PlatformError::Unavailable);
        }
        Ok(())
    }

    fn records(&self) -> Result<Vec<Vec<u8>>> {
        self.paths()?
            .into_iter()
            .map(|path| {
                let file = try_existing(&path, GENERIC_READ, FILE_SHARE_READ, false)?
                    .ok_or(PlatformError::SequenceConflict)?;
                verify_security(&file, false)?;
                let mut record = Vec::new();
                file.take((MAX_RECORD_BYTES + 1) as u64)
                    .read_to_end(&mut record)
                    .map_err(io_error)?;
                if record.len() > MAX_RECORD_BYTES {
                    return Err(PlatformError::InvalidValue);
                }
                Ok(record)
            })
            .collect()
    }

    fn append(&mut self, sequence: usize, record: &[u8]) -> Result<()> {
        if sequence >= MAX_RECORDS || sequence != self.paths()?.len() {
            return Err(PlatformError::SequenceConflict);
        }
        if record.len() > MAX_RECORD_BYTES {
            return Err(PlatformError::InvalidValue);
        }
        let mut tmp = tempfile::Builder::new()
            .prefix("tmp-")
            .make_in(&self.path, create_private_file)
            .map_err(io_error)?;
        verify_security(tmp.as_file(), false)?;
        tmp.as_file_mut().write_all(record).map_err(io_error)?;
        tmp.as_file().sync_all().map_err(io_error)?;
        let source = tmp.into_temp_path();
        let target = self.path.join(format!("{sequence:020}.json"));
        // SAFETY: both paths are local, same directory and NUL-terminated; do
        // not request replacement or copy fallback. The source handle is closed.
        if unsafe {
            MoveFileExW(
                path_wide(&source).as_ptr(),
                path_wide(&target).as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(last_error());
        }
        Ok(())
    }
}

fn io_error(e: io::Error) -> PlatformError {
    match e.raw_os_error() {
        Some(code) => error(code as u32),
        None => PlatformError::Io(e.kind().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_preexisting_untrusted_store_without_repairing_it() {
        let dir = tempfile::tempdir().expect("test directory");
        let precreated = dir.path().join("Kadr");
        fs::create_dir(&precreated).expect("unprotected directory");
        assert!(matches!(
            PrivateStore::open_at(dir.path(), InteractiveUser::test_only(), true),
            Err(PlatformError::AccessDenied)
        ));
        assert!(!precreated.join(LOCK_NAME).exists());
    }

    #[test]
    fn private_temp_store_serializes_publish_and_reopen() {
        let dir = tempfile::tempdir().expect("test directory");
        assert!(
            PrivateStore::open_at(dir.path(), InteractiveUser::test_only(), false)
                .expect("look for absent store")
                .is_none()
        );
        let first = PrivateStore::open_at(dir.path(), InteractiveUser::test_only(), true)
            .expect("create private store")
            .expect("store");
        assert!(matches!(
            PrivateStore::open_at(dir.path(), InteractiveUser::test_only(), false),
            Err(PlatformError::SequenceConflict)
        ));
        assert!(first.journal_existing().expect("inspect journal").is_none());
        let mut journal = first.journal().expect("journal");
        journal.append(0, b"first").expect("publish");
        assert_eq!(
            journal.append(0, b"other"),
            Err(PlatformError::SequenceConflict)
        );
        drop(journal);
        drop(first);
        let reopened = PrivateStore::open_at(dir.path(), InteractiveUser::test_only(), false)
            .expect("reopen")
            .expect("store");
        assert_eq!(
            reopened
                .journal_existing()
                .expect("journal check")
                .expect("journal")
                .records()
                .expect("records"),
            vec![b"first".to_vec()]
        );
    }
}
