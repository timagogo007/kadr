use super::{WindowsPlatform, last_error, wide};
use crate::{EventLog, PlatformError, Result, SystemEvent, event_xml::parse_event_xml};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, GetLastError},
    System::EventLog::*,
};

struct EventHandle(EVT_HANDLE);
impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: successful EvtQuery/EvtNext transfers ownership of one handle.
        unsafe { EvtClose(self.0) };
    }
}

fn render(event: &EventHandle) -> Result<SystemEvent> {
    let mut bytes = 0;
    let mut properties = 0;
    // SAFETY: zero-capacity size probe for an XML event buffer.
    if unsafe {
        EvtRender(
            0,
            event.0,
            EvtRenderEventXml,
            0,
            null_mut(),
            &mut bytes,
            &mut properties,
        )
    } != 0
    {
        return Err(PlatformError::InvalidValue);
    }
    if unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
        return Err(last_error());
    }
    if !(2..=512 * 1024).contains(&bytes) || bytes % 2 != 0 {
        return Err(PlatformError::InvalidValue);
    }
    let mut buffer = vec![0u16; bytes as usize / 2];
    // SAFETY: render into an aligned UTF-16 buffer of the requested capacity.
    if unsafe {
        EvtRender(
            0,
            event.0,
            EvtRenderEventXml,
            bytes,
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut bytes,
            &mut properties,
        )
    } == 0
    {
        return Err(last_error());
    }
    let text = buffer
        .get(..bytes as usize / 2)
        .and_then(|s| s.strip_suffix(&[0]))
        .ok_or(PlatformError::InvalidValue)?;
    let xml = String::from_utf16(text).map_err(|_| PlatformError::InvalidValue)?;
    parse_event_xml(&xml).map_err(|_| PlatformError::InvalidValue)
}

// Keep queries below EvtQuery's 20-expression XPath limit; filter by provider
// and event ID in the OS, not by localized message or a global event-ID list.
fn recent_query(days: u8, matches: &str, events: &mut Vec<SystemEvent>) -> Result<()> {
    let duration_ms = u64::from(days) * 86_400_000;
    let query = wide(&format!(
        "*[System[TimeCreated[timediff(@SystemTime) <= {duration_ms}] and ({matches})]]"
    ));
    let channel = wide("System");
    // SAFETY: local channel, fixed NUL-terminated query, owned handle stays on this thread.
    let handle = unsafe {
        EvtQuery(
            0,
            channel.as_ptr(),
            query.as_ptr(),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        )
    };
    if handle == 0 {
        return Err(last_error());
    }
    let handle = EventHandle(handle);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while events.len() < 4096 && std::time::Instant::now() < deadline {
        let mut raw = 0;
        let mut returned = 0;
        // SAFETY: request exactly one record into an initialized EVT_HANDLE output.
        if unsafe { EvtNext(handle.0, 1, &mut raw, 200, 0, &mut returned) } == 0 {
            return if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                Ok(())
            } else {
                Err(last_error())
            };
        }
        if raw == 0 || returned != 1 {
            return Err(PlatformError::InvalidValue);
        }
        events.push(render(&EventHandle(raw))?);
    }
    // Missing completeness is not evidence of a healthy event log.
    Err(PlatformError::Unavailable)
}

impl EventLog for WindowsPlatform<'_> {
    fn recent(&mut self, days: u8) -> Result<Vec<SystemEvent>> {
        if !(1..=30).contains(&days) {
            return Err(PlatformError::InvalidValue);
        }
        let mut events = Vec::new();
        recent_query(
            days,
            "(Provider[@Name='Display'] and EventID=4101) or (Provider[@Name='nvlddmkm'] and EventID=153) or (Provider[@Name='Microsoft-Windows-WHEA-Logger'] and (EventID=1 or EventID=17 or EventID=18 or EventID=19 or EventID=47))",
            &mut events,
        )?;
        recent_query(
            days,
            "(Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or ((Provider[@Name='Microsoft-Windows-WER-SystemErrorReporting'] or Provider[@Name='BugCheck']) and EventID=1001)",
            &mut events,
        )?;
        recent_query(
            days,
            "(Provider[@Name='disk'] and (EventID=7 or EventID=51 or EventID=153)) or ((Provider[@Name='storahci'] or Provider[@Name='stornvme']) and EventID=129)",
            &mut events,
        )?;
        Ok(events)
    }
}
