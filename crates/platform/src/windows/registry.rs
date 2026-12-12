use super::{InteractiveUser, WindowsPlatform, status, wide};
use crate::{PlatformError, Registry, RegistryHive, RegistryKey, RegistryValue, Result};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND},
    System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_QUERY_VALUE, KEY_WOW64_64KEY, RegCloseKey,
        RegOpenKeyExW, RegQueryValueExW,
    },
};

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: owned key from RegOpenKeyExW, not a predefined hive.
        unsafe { RegCloseKey(self.0) };
    }
}

fn read(root: HKEY, subkey: &str, name: &str) -> Result<Option<RegistryValue>> {
    if subkey.is_empty() || subkey.contains('\0') || name.contains('\0') {
        return Err(PlatformError::InvalidValue);
    }
    let mut key = null_mut();
    // SAFETY: fixed hive, terminated subkey and writable key output; query-only access.
    let code = unsafe {
        RegOpenKeyExW(
            root,
            wide(subkey).as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if matches!(code, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    status(code)?;
    let key = Key(key);
    let name = wide(name);
    for _ in 0..3 {
        let mut bytes = 0;
        let mut kind = 0;
        // SAFETY: documented null buffer size probe.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                null(),
                &mut kind,
                null_mut(),
                &mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        status(code)?;
        if bytes > 64 * 1024 {
            return Err(PlatformError::InvalidValue);
        }
        let mut data = vec![0u8; bytes as usize];
        // SAFETY: buffer covers the advertised bytes, including the zero-size case.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut bytes,
            )
        };
        if code == ERROR_MORE_DATA {
            continue;
        }
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        status(code)?;
        if bytes as usize > data.len() {
            return Err(PlatformError::InvalidValue);
        }
        data.truncate(bytes as usize);
        return Ok(Some(RegistryValue { kind, bytes: data }));
    }
    Err(PlatformError::Unavailable)
}

impl Registry for WindowsPlatform<'_> {
    fn registry_value(&mut self, key: &RegistryKey) -> Result<Option<RegistryValue>> {
        match key.hive {
            RegistryHive::LocalMachine => read(HKEY_LOCAL_MACHINE, &key.subkey, &key.name),
            RegistryHive::InteractiveUser => {
                let user = InteractiveUser::current()?;
                let value = read(
                    HKEY_USERS,
                    &format!("{}\\{}", user.sid_string()?, key.subkey),
                    &key.name,
                )?;
                user.verify()?;
                Ok(value)
            }
        }
    }
    fn set_registry_value(&mut self, _: &RegistryKey, _: Option<&RegistryValue>) -> Result<()> {
        // No production catalog operation currently allows a registry write.
        Err(PlatformError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::*;

    #[test]
    fn query_preserves_missing_empty_and_native_bytes_in_hkcu_sandbox() {
        struct Cleanup(Vec<u16>);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                // SAFETY: delete only the exact sandbox created below.
                unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, self.0.as_ptr()) };
            }
        }
        let path = r"Software\Kadr-Test";
        let mut disposition = 0;
        let mut key = null_mut();
        let subkey = wide(path);
        // SAFETY: Win32 outputs are valid; test never claims a pre-existing key.
        status(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                null(),
                REG_OPTION_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                null(),
                &mut key,
                &mut disposition,
            )
        })
        .expect("open sandbox");
        let key = Key(key);
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        let _cleanup = Cleanup(subkey);
        assert_eq!(
            read(HKEY_CURRENT_USER, path, "sample").expect("missing"),
            None
        );
        let name = wide("sample");
        for data in [&b""[..], &b"\x01\xff\x00\x02"[..]] {
            // SAFETY: exact test-only key handle and valid input buffer.
            status(unsafe {
                RegSetValueExW(
                    key.0,
                    name.as_ptr(),
                    0,
                    REG_BINARY,
                    data.as_ptr(),
                    data.len() as u32,
                )
            })
            .expect("write sandbox value");
            assert_eq!(
                read(HKEY_CURRENT_USER, path, "sample").expect("query"),
                Some(RegistryValue {
                    kind: REG_BINARY,
                    bytes: data.to_vec()
                })
            );
        }
        drop(key);
    }
}
