use super::{WindowsPlatform, error, last_error};
use crate::{EchoEndpoint, EchoSeries, Icmp, PlatformError, Result};
use std::{
    mem::size_of,
    net::{Ipv4Addr, SocketAddr, ToSocketAddrs},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_TIMEOUT, GetLastError, HANDLE, INVALID_HANDLE_VALUE},
    NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, IP_DEST_HOST_UNREACHABLE, IP_DEST_NET_UNREACHABLE,
        IP_DEST_PORT_UNREACHABLE, IP_DEST_PROT_UNREACHABLE, IP_REQ_TIMED_OUT, IP_SUCCESS,
        IP_TTL_EXPIRED_REASSEM, IP_TTL_EXPIRED_TRANSIT, IcmpCloseHandle, IcmpCreateFile,
        IcmpSendEcho2,
    },
};

struct IcmpHandle(HANDLE);
impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: paired with a successful IcmpCreateFile.
        unsafe { IcmpCloseHandle(self.0) };
    }
}

impl Icmp for WindowsPlatform<'_> {
    fn open_echo(&mut self, endpoint: EchoEndpoint) -> Result<Box<dyn EchoSeries>> {
        let address = match endpoint {
            EchoEndpoint::Loopback => Ipv4Addr::LOCALHOST,
            EchoEndpoint::Epic(id) => {
                // Absolute DNS name; do not try user search suffixes. Bind the
                // first public IPv4 address for all 50 rounds. Never expose it.
                (format!("{}.", id.hostname()).as_str(), 0)
                    .to_socket_addrs()
                    .map_err(|_| PlatformError::NameResolution)?
                    .find_map(|addr| match addr {
                        SocketAddr::V4(v4) if public_ipv4(*v4.ip()) => Some(*v4.ip()),
                        _ => None,
                    })
                    .ok_or(PlatformError::NameResolution)?
            }
        };
        open(address, None)
    }
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    // Reject special-use ranges rather than turning a bad DNS response into a LAN probe.
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

struct NativeEcho {
    handle: IcmpHandle,
    address: u32,
    interface: Option<u32>,
}

pub(super) fn open(address: Ipv4Addr, interface: Option<u32>) -> Result<Box<dyn EchoSeries>> {
    // SAFETY: returns a native ICMP handle, or INVALID_HANDLE_VALUE on error.
    let handle = unsafe { IcmpCreateFile() };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error());
    }
    Ok(Box::new(NativeEcho {
        handle: IcmpHandle(handle),
        address: u32::from_ne_bytes(address.octets()),
        interface,
    }))
}

impl EchoSeries for NativeEcho {
    fn probe(&mut self) -> Result<Option<u32>> {
        let address = self.address;
        if let Some(expected) = self.interface {
            let mut actual = 0;
            // SAFETY: writes interface index; this is a routing table lookup, not a probe.
            if unsafe {
                windows_sys::Win32::NetworkManagement::IpHelper::GetBestInterface(
                    address,
                    &mut actual,
                )
            } != 0
                || actual != expected
            {
                return Err(PlatformError::Unavailable);
            }
        }
        let request = b"Kadr";
        #[repr(C)]
        struct Buffer {
            reply: ICMP_ECHO_REPLY,
            payload: [u8; 256],
        }
        let mut buffer = Buffer {
            reply: ICMP_ECHO_REPLY::default(),
            payload: [0; 256],
        };
        // SAFETY: synchronous call; payload lives through the call, the response
        // is aligned and includes room for the payload and ICMP error header.
        let replies = unsafe {
            IcmpSendEcho2(
                self.handle.0,
                null_mut(),
                None,
                null(),
                address,
                request.as_ptr().cast(),
                request.len() as u16,
                null(),
                (&raw mut buffer).cast(),
                size_of::<Buffer>() as u32,
                1000,
            )
        };
        let status = if replies > 0 {
            buffer.reply.Status
        } else {
            unsafe { GetLastError() }
        };
        match status {
            IP_SUCCESS if replies > 0 && buffer.reply.Address == address => {
                Ok(Some(buffer.reply.RoundTripTime))
            }
            ERROR_TIMEOUT
            | IP_REQ_TIMED_OUT
            | IP_DEST_HOST_UNREACHABLE
            | IP_DEST_NET_UNREACHABLE
            | IP_DEST_PORT_UNREACHABLE
            | IP_DEST_PROT_UNREACHABLE
            | IP_TTL_EXPIRED_TRANSIT
            | IP_TTL_EXPIRED_REASSEM => Ok(None),
            IP_SUCCESS => Err(PlatformError::InvalidValue),
            code => Err(error(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epic_lookup_never_accepts_a_private_or_special_destination() {
        for octets in [
            [127, 0, 0, 1],
            [10, 0, 0, 1],
            [172, 16, 0, 1],
            [192, 168, 1, 1],
            [100, 127, 0, 1],
            [169, 254, 1, 1],
            [224, 0, 0, 1],
            [203, 0, 113, 1],
            [255, 255, 255, 255],
        ] {
            assert!(!public_ipv4(Ipv4Addr::from(octets)));
        }
        assert!(public_ipv4(Ipv4Addr::new(8, 8, 8, 8)));
    }
}
