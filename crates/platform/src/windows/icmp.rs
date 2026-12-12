use super::{WindowsPlatform, error, last_error};
use crate::{EchoEndpoint, Icmp, PlatformError, Result};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_TIMEOUT, GetLastError, HANDLE, INVALID_HANDLE_VALUE},
    NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, IP_DEST_HOST_UNREACHABLE, IP_DEST_NET_UNREACHABLE, IP_REQ_TIMED_OUT,
        IP_SUCCESS, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2,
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
    fn echo(&mut self, endpoint: EchoEndpoint) -> Result<Option<u32>> {
        if endpoint != EchoEndpoint::Loopback {
            return Err(PlatformError::Unavailable);
        }
        // SAFETY: returns a native ICMP handle, or INVALID_HANDLE_VALUE on error.
        let handle = unsafe { IcmpCreateFile() };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        let handle = IcmpHandle(handle);
        let address = u32::from_ne_bytes([127, 0, 0, 1]);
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
                handle.0,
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
            | IP_DEST_NET_UNREACHABLE => Ok(None),
            IP_SUCCESS => Err(PlatformError::InvalidValue),
            code => Err(error(code)),
        }
    }
}
