//! DXGI inventory only. Do not instantiate game devices, change profiles or
//! infer the game adapter, VRAM classes or links from enumeration order.
use super::WindowsPlatform;
use crate::{GpuAdapter, GpuDriver, PlatformError, Result};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
};

impl GpuDriver for WindowsPlatform<'_> {
    fn adapters(&mut self) -> Result<Vec<GpuAdapter>> {
        // SAFETY: generated bindings instantiate the requested DXGI factory
        // and own the returned COM interfaces. None are sent across threads.
        let factory: IDXGIFactory1 =
            unsafe { CreateDXGIFactory1() }.map_err(|_| PlatformError::Unavailable)?;
        let mut result = Vec::new();
        for index in 0..128 {
            let adapter = match unsafe { factory.EnumAdapters1(index) } {
                Ok(adapter) => adapter,
                Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => return Ok(result),
                Err(_) => return Err(PlatformError::Unavailable),
            };
            let desc = unsafe { adapter.GetDesc1() }.map_err(|_| PlatformError::Unavailable)?;
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .ok_or(PlatformError::InvalidValue)?;
            let model = String::from_utf16(&desc.Description[..len])
                .ok()
                .filter(|text| !text.trim().is_empty() && !text.chars().any(char::is_control));
            result.push(GpuAdapter {
                model,
                vendor_id: u16::try_from(desc.VendorId).ok().filter(|&id| id != 0),
                dedicated_bytes: u64::try_from(desc.DedicatedVideoMemory)
                    .ok()
                    .filter(|&bytes| bytes != 0),
                ..Default::default()
            });
        }
        Err(PlatformError::InvalidValue)
    }
}
