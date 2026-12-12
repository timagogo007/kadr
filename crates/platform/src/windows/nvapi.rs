//! Narrow NVAPI DRS bridge. ABI and query IDs from NVIDIA/nvapi at
//! 51e5aae4bc40c3ccd3fb7d4dfd94256e7bfc496e (nvapi.h, nvapi_interface.h).
use super::{
    WindowsPlatform,
    epic_install::{self, SHIPPING},
};
use crate::{
    Display, DriverOrigin, DriverProfile, DriverProfiles, DriverSetting, DriverValue, GpuDriver,
    PlatformError, Processes, Result, primary_display_refresh,
};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    mem::{size_of, transmute},
    ptr::null_mut,
    sync::Mutex,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

const WLEN: usize = 2048;
type Wide = [u16; WLEN];
type Handle = *mut c_void;
type Status = i32;
const NOT_FOUND: Status = -160; // NVAPI_SETTING_NOT_FOUND
const GLOBAL_SENTINEL: usize = usize::MAX;
const SHADER_CACHE: u32 = 0x00198fff; // PS_SHADERDISKCACHE_ID; observed only

#[repr(C)]
struct Setting {
    version: u32,
    name: Wide,
    id: u32,
    kind: u32,
    location: u32,
    current_predefined: u32,
    predefined_valid: u32,
    // C pack(4) unions are 4 + NVAPI_BINARY_DATA_MAX bytes, irrespective of
    // the selected alternative. Use the DWORD slot only (kind == 0).
    predefined: [u32; 1025],
    current: [u32; 1025],
}

const fn version<T>(revision: u32) -> u32 {
    size_of::<T>() as u32 | (revision << 16)
}

impl Setting {
    fn new(id: u32) -> Self {
        Self {
            version: version::<Self>(1),
            name: [0; WLEN],
            id,
            kind: 0,
            location: 0,
            current_predefined: 0,
            predefined_valid: 0,
            predefined: [0; 1025],
            current: [0; 1025],
        }
    }

    fn origin(&self, id: u32) -> Result<DriverOrigin> {
        if self.version != version::<Self>(1) || self.id != id || self.kind != 0 {
            return Err(PlatformError::InvalidValue);
        }
        let data = self.current[0];
        match (self.location, self.current_predefined) {
            (0, 0) => Ok(DriverOrigin::User(data)),
            (0, _) => Ok(DriverOrigin::Predefined(data)),
            (1, _) => Ok(DriverOrigin::Global(data)),
            (2, _) => Ok(DriverOrigin::Base(data)),
            (3, _) => Ok(DriverOrigin::Default(data)),
            _ => Err(PlatformError::InvalidValue),
        }
    }
}

#[repr(C)]
struct Application {
    version: u32,
    predefined: u32,
    name: Wide,
    friendly_name: Wide,
    launcher: Wide,
    file_in_folder: Wide,
    flags: u32,
    command_line: Wide,
}
impl Application {
    fn new() -> Self {
        Self {
            version: version::<Self>(4),
            predefined: 0,
            name: [0; WLEN],
            friendly_name: [0; WLEN],
            launcher: [0; WLEN],
            file_in_folder: [0; WLEN],
            flags: 0,
            command_line: [0; WLEN],
        }
    }

    fn association(&self, path: &str) -> Result<String> {
        let name = decode(&self.name)?.replace('\\', "/").to_ascii_lowercase();
        if self.version != version::<Self>(4)
            || self.predefined > 1
            || self.flags != 0
            || self.launcher[0] != 0
            || self.file_in_folder[0] != 0
            || self.command_line[0] != 0
            || !(name.eq_ignore_ascii_case(path) || (self.predefined == 1 && name == SHIPPING))
        {
            return Err(PlatformError::Unavailable);
        }
        Ok(name)
    }
}

#[repr(C)]
struct Profile {
    version: u32,
    name: Wide,
    gpu_support: u32,
    predefined: u32,
    apps: u32,
    settings: u32,
}
impl Profile {
    fn new() -> Self {
        Self {
            version: version::<Self>(1),
            name: [0; WLEN],
            gpu_support: 0,
            predefined: 0,
            apps: 0,
            settings: 0,
        }
    }
}

fn decode(input: &Wide) -> Result<String> {
    let end = input
        .iter()
        .position(|&c| c == 0)
        .filter(|&n| n > 0)
        .ok_or(PlatformError::InvalidValue)?;
    String::from_utf16(&input[..end])
        .ok()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or(PlatformError::InvalidValue)
}

fn encode(text: &str) -> Result<Wide> {
    let mut output = [0; WLEN];
    for (index, ch) in text.encode_utf16().enumerate() {
        if ch == 0 || index >= WLEN - 1 {
            return Err(PlatformError::InvalidValue);
        }
        output[index] = ch;
    }
    Ok(output)
}

fn status(value: Status) -> Result<()> {
    if value == 0 {
        Ok(())
    } else {
        Err(PlatformError::Unavailable)
    }
}

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: owned reference from LoadLibraryExW.
        unsafe { FreeLibrary(self.0) };
    }
}
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type SystemFn = unsafe extern "C" fn() -> Status;
type HandleFn = unsafe extern "C" fn(Handle) -> Status;
type ProfileFn = unsafe extern "C" fn(Handle, *mut Handle) -> Status;

struct Api {
    _library: Library,
    initialized: bool,
    unload: SystemFn,
    create: unsafe extern "C" fn(*mut Handle) -> Status,
    destroy: HandleFn,
    load: HandleFn,
    save: HandleFn,
    find_app: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> Status,
    profile_info: unsafe extern "C" fn(Handle, Handle, *mut Profile) -> Status,
    enum_apps: unsafe extern "C" fn(Handle, Handle, u32, *mut u32, *mut Application) -> Status,
    current_global: ProfileFn,
    base_profile: ProfileFn,
    get: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> Status,
    name: unsafe extern "C" fn(u32, *mut Wide) -> Status,
    set: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> Status,
    delete: unsafe extern "C" fn(Handle, Handle, u32) -> Status,
}

impl Api {
    fn open() -> Result<Self> {
        // SAFETY: NUL-terminated constant, with the System32-only search flag.
        // Never use PATH, the app directory, or any path from Epic's manifests.
        let raw = unsafe {
            LoadLibraryExW(
                super::wide("nvapi64.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if raw.is_null() {
            return Err(PlatformError::Unavailable);
        }
        let library = Library(raw);
        let entry = unsafe { GetProcAddress(raw, c"nvapi_QueryInterface".as_ptr().cast()) }
            .ok_or(PlatformError::Unavailable)?;
        // SAFETY: this is NVAPI's exported x64 query function.
        let query = unsafe { transmute::<unsafe extern "system" fn() -> isize, Query>(entry) };
        macro_rules! resolve {
            ($id:literal, $ty:ty) => {{
                let address = unsafe { query($id) };
                if address.is_null() {
                    return Err(PlatformError::Unavailable);
                }
                // SAFETY: pinned official query ID/signature at each call site;
                // Rust's MSVC x64 C ABI matches NVIDIA's cdecl ABI.
                unsafe { transmute::<*const c_void, $ty>(address) }
            }};
        }
        let initialize: SystemFn = resolve!(0x0150e828, SystemFn);
        let mut api = Self {
            _library: library,
            initialized: false,
            unload: resolve!(0xd22bdd7e, SystemFn),
            create: resolve!(0x0694d52e, unsafe extern "C" fn(*mut Handle) -> Status),
            destroy: resolve!(0xdad9cff8, HandleFn),
            load: resolve!(0x375dbd6b, HandleFn),
            save: resolve!(0xfcbc7e14, HandleFn),
            find_app: resolve!(
                0xeee566b2,
                unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> Status
            ),
            profile_info: resolve!(
                0x61cd6fd6,
                unsafe extern "C" fn(Handle, Handle, *mut Profile) -> Status
            ),
            enum_apps: resolve!(
                0x7fa2173a,
                unsafe extern "C" fn(Handle, Handle, u32, *mut u32, *mut Application) -> Status
            ),
            current_global: resolve!(0x617bff9f, ProfileFn),
            base_profile: resolve!(0xda8466a0, ProfileFn),
            get: resolve!(
                0x73bf8338,
                unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> Status
            ),
            name: resolve!(0xd61cbe6e, unsafe extern "C" fn(u32, *mut Wide) -> Status),
            set: resolve!(
                0x577dd202,
                unsafe extern "C" fn(Handle, Handle, *mut Setting) -> Status
            ),
            delete: resolve!(
                0xe4a26362,
                unsafe extern "C" fn(Handle, Handle, u32) -> Status
            ),
        };
        // SAFETY: the DLL and resolved entry point are live.
        status(unsafe { initialize() })?;
        api.initialized = true;
        Ok(api)
    }
}
impl Drop for Api {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { (self.unload)() };
        }
    }
}

struct Session<'a> {
    api: &'a Api,
    handle: Handle,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.destroy)(self.handle) };
    }
}
impl<'a> Session<'a> {
    fn open(api: &'a Api) -> Result<Self> {
        let mut handle = null_mut();
        status(unsafe { (api.create)(&mut handle) })?;
        if handle.is_null() {
            return Err(PlatformError::InvalidValue);
        }
        let session = Self { api, handle };
        status(unsafe { (api.load)(handle) })?;
        Ok(session)
    }

    fn profile(&self, path: &str) -> Result<BoundProfile<'_, 'a>> {
        let mut arg = encode(path)?;
        let (mut h, mut global, mut base) = (null_mut(), null_mut(), null_mut());
        let (mut found, mut listed, mut info) =
            (Application::new(), Application::new(), Profile::new());
        // SAFETY: session is open, ABI structures are versioned, and the driver
        // receives a mutable fully qualified path and exactly one app slot.
        unsafe {
            status((self.api.find_app)(
                self.handle,
                arg.as_mut_ptr(),
                &mut h,
                &mut found,
            ))?;
            status((self.api.current_global)(self.handle, &mut global))?;
            status((self.api.base_profile)(self.handle, &mut base))?;
            if h.is_null() || h == global || h == base || h as usize == GLOBAL_SENTINEL {
                return Err(PlatformError::Unavailable);
            }
            status((self.api.profile_info)(self.handle, h, &mut info))?;
            if info.version != version::<Profile>(1) || info.predefined > 1 || info.apps != 1 {
                return Err(PlatformError::Unavailable);
            }
            let mut count = 1;
            status((self.api.enum_apps)(
                self.handle,
                h,
                0,
                &mut count,
                &mut listed,
            ))?;
            if count != 1 {
                return Err(PlatformError::Unavailable);
            }
        }
        let name = found.association(path)?;
        if listed.association(path)? != name
            || listed.predefined != found.predefined
            || (name == SHIPPING && info.predefined != 1)
        {
            return Err(PlatformError::Unavailable);
        }
        let profile = decode(&info.name)?.to_ascii_lowercase();
        let mut digest = Sha256::new();
        for part in ["kadr-drs-v1", &path.to_ascii_lowercase(), &profile, &name] {
            digest.update(part.as_bytes());
            digest.update([0]);
        }
        digest.update(info.predefined.to_le_bytes());
        digest.update(found.predefined.to_le_bytes());
        Ok(BoundProfile {
            session: self,
            handle: h,
            binding: digest.finalize().into(),
        })
    }
}

struct BoundProfile<'s, 'api> {
    session: &'s Session<'api>,
    handle: Handle,
    binding: [u8; 32],
}
impl BoundProfile<'_, '_> {
    fn origin(&self, id: u32) -> Result<DriverOrigin> {
        let s = self.session;
        let mut setting = Setting::new(id);
        match unsafe { (s.api.get)(s.handle, self.handle, id, &mut setting) } {
            NOT_FOUND => {
                // The runtime must recognize the setting before we call it absent.
                let mut name = [0; WLEN];
                status(unsafe { (s.api.name)(id, &mut name) })?;
                decode(&name)?;
                Ok(DriverOrigin::Absent)
            }
            rc => {
                status(rc)?;
                setting.origin(id)
            }
        }
    }

    fn read(&self, setting: DriverSetting) -> Result<DriverValue> {
        let value = DriverValue {
            profile: self.binding,
            origin: self.origin(setting.id())?,
        };
        if !value.valid_for(setting) {
            return Err(PlatformError::InvalidValue);
        }
        Ok(value)
    }

    /// Stage and reread in memory. The caller publishes once, through SaveSettings.
    fn stage(&self, setting: DriverSetting, origin: DriverOrigin) -> Result<()> {
        let s = self.session;
        let id = setting.id();
        match origin {
            DriverOrigin::User(dword) => {
                let mut payload = Setting::new(id);
                payload.current[0] = dword;
                status(unsafe { (s.api.set)(s.handle, self.handle, &mut payload) })?;
            }
            _ => status(unsafe { (s.api.delete)(s.handle, self.handle, id) })?,
        }
        if self.read(setting)?.origin != origin {
            return Err(PlatformError::Unavailable);
        }
        Ok(())
    }
}

static NVAPI: Mutex<()> = Mutex::new(());
fn use_profile<T>(
    platform: &mut WindowsPlatform<'_>,
    action: impl FnOnce(&mut WindowsPlatform<'_>, &BoundProfile<'_, '_>) -> Result<T>,
) -> Result<T> {
    if !platform
        .adapters()?
        .iter()
        .any(|gpu| gpu.vendor_id == Some(0x10de))
    {
        return Err(PlatformError::Unavailable);
    }
    let install = epic_install::locate()?;
    let _lock = NVAPI.lock().map_err(|_| PlatformError::Unavailable)?;
    let api = Api::open()?;
    let session = Session::open(&api)?;
    action(platform, &session.profile(&install.path)?)
}

impl DriverProfiles for WindowsPlatform<'_> {
    fn driver_value(&mut self, setting: DriverSetting) -> Result<DriverValue> {
        use_profile(self, |_, profile| profile.read(setting))
    }

    fn set_driver_value(
        &mut self,
        setting: DriverSetting,
        expected: DriverValue,
        value: DriverValue,
    ) -> Result<()> {
        self.require_user()?;
        if !expected.valid_for(setting)
            || !value.valid_for(setting)
            || expected.profile != value.profile
        {
            return Err(PlatformError::InvalidValue);
        }
        use_profile(self, |platform, profile| {
            if profile.read(setting)? != expected {
                return Err(PlatformError::Unavailable);
            }
            profile.stage(setting, value.origin)?;
            // Prove that an override can be removed to reach the exact inherited
            // or predefined state before publishing it for the first time.
            if !matches!(expected.origin, DriverOrigin::User(_))
                && matches!(value.origin, DriverOrigin::User(_))
            {
                profile.stage(setting, expected.origin)?;
                profile.stage(setting, value.origin)?;
            }
            platform.require_user()?;
            if platform.fortnite_running()? {
                return Err(PlatformError::GameRunning);
            }
            // SAFETY: live session; one allowlisted DWORD staged, no other
            // overrides or profile changes. Engine verifies in a fresh session.
            status(unsafe { (profile.session.api.save)(profile.session.handle) })
        })
    }

    fn driver_primary_millihz(&mut self) -> Result<u32> {
        primary_display_refresh(&self.refresh_rates()?)
    }

    fn nvidia_profile(&mut self) -> Result<DriverProfile> {
        use_profile(self, |_, profile| {
            let read = |setting| profile.read(setting).ok().and_then(|v| v.origin.dword());
            let cache = profile
                .origin(SHADER_CACHE)
                .ok()
                .and_then(DriverOrigin::dword);
            // The legacy DWORD does not establish the effect of the modern
            // global Shader Cache Size control. Only report a confirmed off bit.
            Ok(DriverProfile {
                forces_vsync: read(DriverSetting::Vsync).map(DriverSetting::forces_vsync),
                frame_cap_fps: read(DriverSetting::FrameLimit),
                prefers_max_power: read(DriverSetting::Power).map(|n| n == 1),
                shader_cache_enabled: if cache == Some(0) { Some(false) } else { None },
                ..Default::default()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of};

    #[test]
    fn official_drs_x64_layout() {
        assert_eq!((size_of::<Setting>(), align_of::<Setting>()), (12320, 4));
        assert_eq!(offset_of!(Setting, id), 4100);
        assert_eq!(offset_of!(Setting, kind), 4104);
        assert_eq!(offset_of!(Setting, location), 4108);
        assert_eq!(offset_of!(Setting, current_predefined), 4112);
        assert_eq!(offset_of!(Setting, predefined_valid), 4116);
        assert_eq!(offset_of!(Setting, predefined), 4120);
        assert_eq!(offset_of!(Setting, current), 8220);
        assert_eq!(
            (size_of::<Application>(), align_of::<Application>()),
            (20492, 4)
        );
        assert_eq!(offset_of!(Application, name), 8);
        assert_eq!(offset_of!(Application, launcher), 8200);
        assert_eq!(offset_of!(Application, file_in_folder), 12296);
        assert_eq!(offset_of!(Application, flags), 16392);
        assert_eq!(offset_of!(Application, command_line), 16396);
        assert_eq!((size_of::<Profile>(), align_of::<Profile>()), (4116, 4));
        assert_eq!(offset_of!(Profile, gpu_support), 4100);
        assert_eq!(offset_of!(Profile, apps), 4108);
        assert_eq!(Setting::new(0).version, 0x13020);
        assert_eq!(Application::new().version, 0x4500c);
        assert_eq!(Profile::new().version, 0x11014);
    }

    #[test]
    fn decode_dword_origin_and_reject_ambiguous_associations() {
        let mut value = Setting::new(DriverSetting::Power.id());
        value.current[0] = 1;
        assert_eq!(value.origin(value.id), Ok(DriverOrigin::User(1)));
        value.current_predefined = 1;
        assert_eq!(value.origin(value.id), Ok(DriverOrigin::Predefined(1)));
        value.location = 1;
        value.current_predefined = 0;
        assert_eq!(value.origin(value.id), Ok(DriverOrigin::Global(1)));
        value.kind = 1;
        assert!(value.origin(value.id).is_err());
        let mut app = Application::new();
        app.name = encode(SHIPPING).unwrap();
        let path = format!("C:/Games/Fortnite/{SHIPPING}");
        assert!(app.association(&path).is_err());
        app.predefined = 1;
        assert!(app.association(&path).is_ok());
        app.flags = 2;
        assert!(app.association(&path).is_err());
    }
}
