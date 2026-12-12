//! SMBIOS Type 17 memory facts. Never dereference the string table or export
//! firmware handles, labels, manufacturers, serial numbers or asset tags.
use super::{WindowsPlatform, last_error};
use crate::{Devices, MemoryKind, MemoryModule, PlatformError, Result};
use std::ptr::null_mut;
use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

const RSMB: u32 = u32::from_be_bytes(*b"RSMB");

impl Devices for WindowsPlatform<'_> {
    fn memory_modules(&mut self) -> Result<Vec<MemoryModule>> {
        // SAFETY: documented null/zero size probe for the raw SMBIOS data.
        let size = unsafe { GetSystemFirmwareTable(RSMB, 0, null_mut(), 0) };
        if size == 0 {
            return Err(last_error());
        }
        if !(8..=2 * 1024 * 1024).contains(&size) {
            return Err(PlatformError::InvalidValue);
        }
        let mut bytes = vec![0u8; size as usize];
        // SAFETY: byte buffer is initialized and exactly `size` bytes long.
        let written = unsafe { GetSystemFirmwareTable(RSMB, 0, bytes.as_mut_ptr().cast(), size) };
        if written == 0 {
            return Err(last_error());
        }
        let bytes = bytes
            .get(..written as usize)
            .ok_or(PlatformError::InvalidValue)?;
        memory_modules(bytes).ok_or(PlatformError::Unavailable)
    }
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}
fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

// DSP0134 3.7.0: RawSMBIOSData is the Windows header, followed by a
// sequence of formatted structures and double-NUL terminated string sets.
fn memory_modules(raw: &[u8]) -> Option<Vec<MemoryModule>> {
    let version = (raw.get(1).copied()?, raw.get(2).copied()?);
    let length = u32_at(raw, 4)? as usize;
    let mut rest = raw.get(8..8_usize.checked_add(length)?)?;
    let mut modules = Vec::new();
    while !rest.is_empty() {
        let kind = *rest.first()?;
        let formatted_len = usize::from(*rest.get(1)?);
        if formatted_len < 4 {
            return None;
        }
        let formatted = rest.get(..formatted_len)?;
        let strings = rest.get(formatted_len..)?;
        let end = strings.windows(2).position(|pair| pair == [0, 0])?;
        rest = strings.get(end + 2..)?;
        if kind == 127 {
            return (!modules.is_empty()).then_some(modules);
        }
        if kind != 17 {
            continue;
        }
        let size = u16_at(formatted, 0x0c)?;
        if size == 0 {
            continue;
        }
        // Unknown size may be populated; a missing module would make the
        // single-module diagnosis unsafe. Decline the entire observation.
        if size == 0xffff || modules.len() == 4096 {
            return None;
        }
        let bytes = match size {
            0x7fff => u64::from(u32_at(formatted, 0x1c)? & 0x7fff_ffff) * 1024 * 1024,
            size if size & 0x8000 != 0 => u64::from(size & 0x7fff) * 1024,
            size => u64::from(size) * 1024 * 1024,
        };
        if bytes == 0 {
            return None;
        }
        let kind = formatted.get(0x12).and_then(|kind| match kind {
            0 | 2 => None,
            0x1a => Some(MemoryKind::Ddr4),
            0x22 => Some(MemoryKind::Ddr5),
            _ => Some(MemoryKind::Other),
        });
        // Only interpret this as MT/s for modern SMBIOS versions.
        let configured_mt_s = (version >= (3, 1))
            .then(|| match u16_at(formatted, 0x20)? {
                0 => None,
                0xffff => u32_at(formatted, 0x58).filter(|&speed| speed != 0),
                v => Some(u32::from(v)),
            })
            .flatten();
        modules.push(MemoryModule {
            bytes: Some(bytes),
            configured_mt_s,
            kind,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(size: u16) -> Vec<u8> {
        let mut record = vec![0; 0x24];
        record[0] = 17;
        record[1] = 0x24;
        record[0x0c..0x0e].copy_from_slice(&size.to_le_bytes());
        record[0x12] = 0x1a;
        record[0x20..0x22].copy_from_slice(&3200u16.to_le_bytes());
        record.extend_from_slice(&[0, 0, 127, 4, 0xff, 0xff, 0, 0]);
        let mut out = vec![0, 3, 3, 0];
        out.extend_from_slice(&(record.len() as u32).to_le_bytes());
        out.extend_from_slice(&record);
        out
    }
    #[test]
    fn only_valid_populated_firmware_records_produce_observations() {
        let valid = fixture(8192);
        let modules = memory_modules(&valid).expect("parse fixture");
        assert_eq!(
            modules,
            vec![MemoryModule {
                bytes: Some(8 * 1024 * 1024 * 1024),
                configured_mt_s: Some(3200),
                kind: Some(MemoryKind::Ddr4)
            }]
        );
        assert!(memory_modules(&fixture(0)).is_none());
        assert!(memory_modules(&fixture(0xffff)).is_none());
        for end in 0..valid.len() {
            assert!(memory_modules(&valid[..end]).is_none());
        }
    }
}
