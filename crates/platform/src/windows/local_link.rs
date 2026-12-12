//! Explicit local diagnostics. Do not resolve a hostname or ask WLAN to scan.
use super::{icmp, network, status, wide};
use crate::{EchoSeries, LinkMedium, LocalLink, PlatformError, Result, WifiBand};
use std::{
    ffi::c_void,
    mem::{offset_of, size_of},
    net::Ipv4Addr,
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HANDLE, HMODULE},
        NetworkManagement::{
            IpHelper::*,
            Ndis::{IfOperStatusUp, MediaConnectStateConnected},
            WiFi::*,
        },
        Networking::WinSock::AF_INET,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::GUID,
};

#[derive(Eq, PartialEq)]
struct Route {
    luid: u64,
    index: u32,
    next_hop: Ipv4Addr,
}

impl Route {
    fn current() -> Result<Self> {
        let mut best = None::<(u64, Self)>;
        let mut ambiguous = false;
        let mut incomplete = false;
        network::default_rows(AF_INET, |row| {
            let mut ip = MIB_IPINTERFACE_ROW {
                Family: AF_INET,
                InterfaceLuid: row.InterfaceLuid,
                ..Default::default()
            };
            // SAFETY: selects the interface by its route LUID and IPv4 family.
            if unsafe { GetIpInterfaceEntry(&mut ip) } != 0 {
                incomplete = true;
                return;
            }
            if !ip.Connected || ip.DisableDefaultRoutes {
                return;
            }
            if row.Metric == u32::MAX || ip.Metric == u32::MAX {
                incomplete = true;
                return;
            }
            // SAFETY: the table was requested with AF_INET; check the union's family before reading its IPv4 variant.
            let hop = unsafe {
                if row.NextHop.si_family != AF_INET {
                    incomplete = true;
                    return;
                }
                Ipv4Addr::from(row.NextHop.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes())
            };
            let candidate = Self {
                luid: unsafe { row.InterfaceLuid.Value },
                index: row.InterfaceIndex,
                next_hop: hop,
            };
            let metric = u64::from(row.Metric) + u64::from(ip.Metric);
            match &best {
                Some((current, _)) if *current < metric => {}
                Some((current, old)) if *current == metric => {
                    ambiguous |= old != &candidate;
                }
                _ => {
                    best = Some((metric, candidate));
                    ambiguous = false;
                }
            }
        })?;
        if incomplete || ambiguous {
            return Err(PlatformError::Unavailable);
        }
        best.map(|(_, r)| r).ok_or(PlatformError::Unavailable)
    }

    fn connected_row(&self) -> Result<MIB_IF_ROW2> {
        let mut row = MIB_IF_ROW2::default();
        row.InterfaceLuid.Value = self.luid;
        // SAFETY: writes one initialized row; nonzero LUID selects the same interface.
        status(unsafe { GetIfEntry2(&mut row) })?;
        if row.InterfaceIndex != self.index
            || row.OperStatus != IfOperStatusUp
            || row.MediaConnectState != MediaConnectStateConnected
        {
            return Err(PlatformError::Unavailable);
        }
        Ok(row)
    }
}

pub struct LocalProbe(Route);
impl LocalProbe {
    pub fn open() -> Result<Self> {
        Ok(Self(Route::current()?))
    }
    pub fn is_current(&self) -> bool {
        Route::current().is_ok_and(|new| new == self.0) && self.0.connected_row().is_ok()
    }

    pub fn sample_link(&self) -> Result<LocalLink> {
        let before = self.0.connected_row()?;
        let start = Instant::now();
        thread::sleep(Duration::from_secs(3));
        let after = self.0.connected_row()?;
        let elapsed = start.elapsed();
        let medium = network::link_medium(&after);
        let rate = |bps| {
            (medium != LinkMedium::Other && (1_000_000..u64::MAX).contains(&bps))
                .then_some(bps / 1_000_000)
        };
        let traffic = (|| {
            let rx = after.InOctets.checked_sub(before.InOctets)?;
            let tx = after.OutOctets.checked_sub(before.OutOctets)?;
            u64::try_from((u128::from(rx) + u128::from(tx)) * 1_000 / elapsed.as_millis()).ok()
        })();
        let mut link = LocalLink {
            medium: Some(medium),
            receive_mbps: rate(after.ReceiveLinkSpeed),
            transmit_mbps: rate(after.TransmitLinkSpeed),
            traffic_bytes_per_second: traffic,
            ..Default::default()
        };
        if medium == LinkMedium::Wifi {
            observe_wifi(&after.InterfaceGuid, &mut link);
        }
        if !self.is_current() {
            return Err(PlatformError::Unavailable);
        }
        Ok(link)
    }

    pub fn open_gateway(&self) -> Result<Box<dyn EchoSeries>> {
        let row = self.0.connected_row()?;
        let ip = self.0.next_hop;
        // No local diagnosis through a virtual VPN interface, on-link default,
        // invalid address or a changed route. No other target is substituted.
        if network::link_medium(&row) == LinkMedium::Other
            || !self.is_current()
            || matches!(ip.octets(), [0 | 127 | 224..=255, ..])
        {
            return Err(PlatformError::Unavailable);
        }
        icmp::open(ip, Some(self.0.index))
    }
}

// WLAN AutoConfig and even wlanapi.dll may be absent on Server. Resolve only
// documented exports from System32 on an explicit local test.
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
type Close = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type Free = unsafe extern "system" fn(*const c_void);
type Query = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    WLAN_INTF_OPCODE,
    *const c_void,
    *mut u32,
    *mut *mut c_void,
    *mut WLAN_OPCODE_VALUE_TYPE,
) -> u32;
type Bss = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    *const DOT11_SSID,
    DOT11_BSS_TYPE,
    i32,
    *const c_void,
    *mut *mut WLAN_BSS_LIST,
) -> u32;
struct Wlan {
    handle: HANDLE,
    close: Close,
    free: Free,
    query: Query,
    bss: Bss,
    _library: Library,
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle, null());
        }
    }
}
struct Data<T>(*mut T, Free);
impl<T> Drop for Data<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                (self.1)(self.0.cast());
            }
        }
    }
}
impl Wlan {
    fn open() -> Result<Self> {
        // SAFETY: fixed NUL-terminated name; restrict loading to System32.
        let module = unsafe {
            LoadLibraryExW(
                wide("wlanapi.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(PlatformError::Unavailable);
        }
        let library = Library(module);
        macro_rules! bind {
            ($name:literal, $ty:ty) => {{
                // SAFETY: fixed documented SDK name and ABI; library retained through handle close.
                let ptr = unsafe { GetProcAddress(library.0, concat!($name, "\0").as_ptr()) }
                    .ok_or(PlatformError::Unavailable)?;
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(ptr) }
            }};
        }
        let open = bind!(
            "WlanOpenHandle",
            unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32
        );
        let close = bind!("WlanCloseHandle", Close);
        let free = bind!("WlanFreeMemory", Free);
        let query = bind!("WlanQueryInterface", Query);
        let bss = bind!("WlanGetNetworkBssList", Bss);
        let mut handle = null_mut();
        let mut version = 0;
        // SAFETY: valid out parameters; API v2 is documented for Windows Vista and later.
        status(unsafe { open(2, null(), &mut version, &mut handle) })?;
        Ok(Self {
            handle,
            close,
            free,
            query,
            bss,
            _library: library,
        })
    }
    fn query<T: Copy>(&self, guid: &GUID, opcode: WLAN_INTF_OPCODE) -> Option<T> {
        let mut data = Data::<c_void>(null_mut(), self.free);
        let mut length = 0;
        // SAFETY: writable out parameters, GUID identifies the live interface;
        // only caller-selected fixed query types matching the documented opcode.
        status(unsafe {
            (self.query)(
                self.handle,
                guid,
                opcode,
                null(),
                &mut length,
                &mut data.0,
                null_mut(),
            )
        })
        .ok()?;
        if data.0.is_null() || (length as usize) < size_of::<T>() {
            return None;
        }
        Some(unsafe { data.0.cast::<T>().read_unaligned() })
    }

    fn band(&self, guid: &GUID, conn: &WLAN_CONNECTION_ATTRIBUTES) -> Option<WifiBand> {
        let a = &conn.wlanAssociationAttributes;
        if a.dot11Ssid.uSSIDLength == 0
            || a.dot11Ssid.uSSIDLength as usize > a.dot11Ssid.ucSSID.len()
        {
            return None;
        }
        let mut data = Data::<WLAN_BSS_LIST>(null_mut(), self.free);
        // SAFETY: request cached entries matching the associated SSID/security;
        // no scan and no transmission. The list is freed even on early return.
        status(unsafe {
            (self.bss)(
                self.handle,
                guid,
                &a.dot11Ssid,
                a.dot11BssType,
                conn.wlanSecurityAttributes.bSecurityEnabled,
                null(),
                &mut data.0,
            )
        })
        .ok()?;
        if data.0.is_null() {
            return None;
        }
        // SAFETY: success yields a list with a fixed two-DWORD header and variable array.
        let header = data.0.cast::<u32>();
        let (bytes, count) = unsafe { (*header as usize, *header.add(1) as usize) };
        let offset = offset_of!(WLAN_BSS_LIST, wlanBssEntries);
        if count > 4096 || offset + count * size_of::<WLAN_BSS_ENTRY>() > bytes {
            return None;
        }
        let entries = unsafe { data.0.cast::<u8>().add(offset).cast::<WLAN_BSS_ENTRY>() };
        let mut frequency = None;
        for i in 0..count {
            // Read only the BSSID and frequency, not the adjacent fields or IE data.
            // SAFETY: the two fixed-size fields lie inside the checked array.
            let (bssid, khz) = unsafe {
                let entry = entries.add(i);
                (
                    (&raw const (*entry).dot11Bssid).read(),
                    (&raw const (*entry).ulChCenterFrequency).read(),
                )
            };
            if bssid == a.dot11Bssid {
                if frequency.is_some_and(|f| f != khz) {
                    return None;
                }
                frequency = Some(khz);
            }
        }
        match frequency? {
            2_400_000..=2_500_000 => Some(WifiBand::Ghz2_4),
            4_900_000..=5_900_000 => Some(WifiBand::Ghz5),
            5_925_000..=7_125_000 => Some(WifiBand::Ghz6),
            _ => None,
        }
    }
}

fn observe_wifi(guid: &GUID, link: &mut LocalLink) {
    let Ok(wlan) = Wlan::open() else { return };
    let connection = || {
        wlan.query::<WLAN_CONNECTION_ATTRIBUTES>(guid, wlan_intf_opcode_current_connection)
            .filter(|conn| conn.isState == wlan_interface_state_connected)
    };
    let Some(before) = connection() else { return };
    let channel = wlan
        .query::<u32>(guid, wlan_intf_opcode_channel_number)
        .filter(|&ch| (1..=233).contains(&ch));
    let band = wlan.band(guid, &before);
    let Some(after) = connection() else { return };
    if before.wlanAssociationAttributes.dot11Bssid == after.wlanAssociationAttributes.dot11Bssid {
        link.wifi_channel = channel;
        link.wifi_band = band;
        link.wifi_signal_percent = u8::try_from(after.wlanAssociationAttributes.wlanSignalQuality)
            .ok()
            .filter(|&n| n <= 100);
    }
}
