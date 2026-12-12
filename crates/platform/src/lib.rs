#![forbid(unsafe_code)]

pub mod fake;
pub mod journal;
mod mutation;

pub use mutation::*;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, PlatformError>;

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum PlatformError {
    #[error("operation unavailable")]
    Unavailable,
    #[error("access denied")]
    AccessDenied,
    #[error("unexpected value type")]
    InvalidValue,
    #[error("injected failure")]
    Injected,
    #[error("journal sequence conflict")]
    SequenceConflict,
    #[error("platform I/O failed: {0}")]
    Io(String),
}

// Read-oriented ports. Expand these observations as collectors gain real consumers;
// callers cannot supply arbitrary commands, paths, counter names or network hosts.
pub trait Bcd {
    fn timer_override(&mut self, option: BcdTimer) -> Result<Option<bool>>;
}
pub trait NetAdapters {
    fn links(&mut self) -> Result<Vec<NetLink>>;
}
pub trait Display {
    fn refresh_rates(&mut self) -> Result<Vec<DisplayRefresh>>;
}
pub trait GpuDriver {
    fn adapters(&mut self) -> Result<Vec<GpuAdapter>>;
}
pub trait OptionalFeatures {
    fn enabled(&mut self, feature: OptionalFeature) -> Result<bool>;
}
pub trait EventLog {
    fn recent(&mut self, days: u8) -> Result<Vec<SystemEvent>>;
}
pub trait PerfCounters {
    fn sample(&mut self) -> Result<Utilization>;
}
pub trait Devices {
    fn memory_modules(&mut self) -> Result<Vec<MemoryModule>>;
}
pub trait Storage {
    fn volumes(&mut self) -> Result<Vec<Volume>>;
}
pub trait Processes {
    fn fortnite_running(&mut self) -> Result<bool>;
}
pub trait SystemInfo {
    fn system(&mut self) -> Result<SystemSnapshot>;
}
pub trait Icmp {
    fn echo(&mut self, endpoint: EchoEndpoint) -> Result<Option<u32>>;
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum BcdTimer {
    UsePlatformClock,
    UsePlatformTick,
    DisableDynamicTick,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum OptionalFeature {
    VirtualMachinePlatform,
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum EchoEndpoint {
    Loopback,
    DefaultGateway,
    Epic(EpicRegion),
}
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum EpicRegion {
    NaEast,
    NaCentral,
    NaWest,
    Europe,
    Oceania,
    Brazil,
    Asia,
    MiddleEast,
}

macro_rules! observations {
    ($($name:ident { $($field:ident: $ty:ty),* $(,)? })*) => { $(
        #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
        pub struct $name { $(pub $field: $ty),* }
    )* };
}
observations! {
    NetLink { wireless: bool, megabits_per_second: u64 }
    DisplayRefresh { current_millihz: u32, highest_millihz: u32 }
    GpuAdapter { vendor_id: u16, dedicated_bytes: u64 }
    SystemEvent { provider: String, id: u32, unix_ms: u64 }
    Utilization { cpu_percent: u8, memory_percent: u8 }
    MemoryModule { bytes: u64, configured_mt_s: Option<u32> }
    Volume { total_bytes: u64, free_bytes: u64, solid_state: Option<bool> }
    SystemSnapshot { windows_build: u32, logical_processors: u16, uptime_seconds: u64 }
}
