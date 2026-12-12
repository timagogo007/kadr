//! Read local route/adapter state without DNS, sockets, external traffic or
//! publication of interface IDs, MACs, gateway addresses or network names.
use super::{WindowsPlatform, status};
use crate::{LinkMedium, NetAdapters, NetLink, PlatformError, Result};
use std::{collections::BTreeSet, mem::offset_of, ptr::null_mut};
use windows_sys::Win32::{
    NetworkManagement::{
        IpHelper::*,
        Ndis::{IfOperStatusUp, MediaConnectStateConnected},
    },
    Networking::WinSock::AF_UNSPEC,
};

struct Table<T>(*mut T);
impl<T> Drop for Table<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocation was returned by an IP Helper table API.
            unsafe { FreeMibTable(self.0.cast()) };
        }
    }
}

fn defaults() -> Result<BTreeSet<u32>> {
    let mut table = Table::<MIB_IPFORWARD_TABLE2>(null_mut());
    // SAFETY: writable buffer pointer; AF_UNSPEC requests both IP families.
    status(unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table.0) })?;
    if table.0.is_null() {
        return Err(PlatformError::InvalidValue);
    }
    // SAFETY: the table starts with the count and contains that many aligned rows.
    let count = unsafe { *table.0.cast::<u32>() } as usize;
    if count > 65536 {
        return Err(PlatformError::InvalidValue);
    }
    let rows = unsafe {
        table
            .0
            .cast::<u8>()
            .add(offset_of!(MIB_IPFORWARD_TABLE2, Table))
            .cast::<MIB_IPFORWARD_ROW2>()
    };
    let mut defaults = BTreeSet::new();
    for i in 0..count {
        let row = unsafe { &*rows.add(i) };
        if !row.Loopback && row.ValidLifetime != 0 && row.DestinationPrefix.PrefixLength == 0 {
            defaults.insert(row.InterfaceIndex);
        }
    }
    Ok(defaults)
}

impl NetAdapters for WindowsPlatform<'_> {
    fn links(&mut self) -> Result<Vec<NetLink>> {
        let routes = defaults()?;
        let mut table = Table::<MIB_IF_TABLE2>(null_mut());
        // SAFETY: writable out pointer; success yields a live count and row array.
        status(unsafe { GetIfTable2(&mut table.0) })?;
        if table.0.is_null() {
            return Err(PlatformError::InvalidValue);
        }
        let count = unsafe { *table.0.cast::<u32>() } as usize;
        if count > 4096 {
            return Err(PlatformError::InvalidValue);
        }
        // SAFETY: use the ABI offset to honor the alignment of the flexible array.
        let rows = unsafe {
            table
                .0
                .cast::<u8>()
                .add(offset_of!(MIB_IF_TABLE2, Table))
                .cast::<MIB_IF_ROW2>()
        };
        let mut result = Vec::new();
        for i in 0..count {
            let row = unsafe { &*rows.add(i) };
            if row.OperStatus != IfOperStatusUp
                || row.MediaConnectState != MediaConnectStateConnected
            {
                continue;
            }
            // HardwareInterface is the first flag bit. Do not attribute a
            // virtual NIC's synthetic link rate to an Ethernet cable.
            let hardware = row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            let medium = match (hardware, row.Type) {
                (true, IF_TYPE_ETHERNET_CSMACD) => LinkMedium::Ethernet,
                (true, IF_TYPE_IEEE80211) => LinkMedium::Wifi,
                _ => LinkMedium::Other,
            };
            let rates = (row.TransmitLinkSpeed, row.ReceiveLinkSpeed);
            let negotiated_mbps = (medium != LinkMedium::Other
                && rates.0 == rates.1
                && rates.0 != u64::MAX
                && rates.0 >= 1_000_000)
                .then_some(rates.0 / 1_000_000);
            result.push(NetLink {
                default_route: routes.contains(&row.InterfaceIndex),
                medium: Some(medium),
                negotiated_mbps,
                ..Default::default()
            });
        }
        // Never mistake an unstable read for a healthy network observation.
        if defaults()? != routes {
            return Err(PlatformError::Unavailable);
        }
        Ok(result)
    }
}
