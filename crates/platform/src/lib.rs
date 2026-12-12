#![deny(unsafe_code)]

pub mod event_xml;
pub mod fake;
pub mod journal;
mod mutation;
mod observation;
#[cfg(windows)]
#[allow(unsafe_code)] // Win32 FFI is confined to the native platform.
pub mod windows;

pub use mutation::*;
pub use observation::*;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, PlatformError>;

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum PlatformError {
    #[error("operation unavailable")]
    Unavailable,
    #[error("no usable DNS address")]
    NameResolution,
    #[error("access denied")]
    AccessDenied,
    #[error("Fortnite is running")]
    GameRunning,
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
    /// Measure while the game is not running; decline if a valid idle sample cannot be taken.
    fn idle_sample(&mut self, seconds: u8) -> Result<Utilization>;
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
    fn open_echo(&mut self, endpoint: EchoEndpoint) -> Result<Box<dyn EchoSeries>>;
}

/// Target is bound once for a whole series. None is a round with no echo reply;
/// errors make the series unavailable rather than inflating its packet loss.
pub trait EchoSeries {
    fn probe(&mut self) -> Result<Option<u32>>;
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
    HypervisorEnforcedCodeIntegrity,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EchoEndpoint {
    Loopback,
    Epic(EpicSubregion),
}

// Epic replaced the old matchmaking-region endpoints with per-datacenter probes.
// https://www.epicgames.com/help/en-US/c-202300000001636/c-202300000001690/a202300000010042
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EpicSubregion {
    Oregon,
    NorthernCalifornia,
    Iowa,
    Texas,
    Mexico,
    Ohio,
    Virginia,
    UnitedKingdom,
    France,
    Germany,
    SaoPaulo,
    Tokyo,
    Sydney,
    Bahrain,
    Mumbai,
    Israel,
}
impl EpicSubregion {
    pub const ALL: [Self; 16] = {
        use EpicSubregion::*;
        [
            Oregon,
            NorthernCalifornia,
            Iowa,
            Texas,
            Mexico,
            Ohio,
            Virginia,
            UnitedKingdom,
            France,
            Germany,
            SaoPaulo,
            Tokyo,
            Sydney,
            Bahrain,
            Mumbai,
            Israel,
        ]
    };

    pub const fn hostname(self) -> &'static str {
        macro_rules! epic {
            ($code:literal) => {
                concat!("ping-", $code, ".ds.on.epicgames.com")
            };
        }
        match self {
            Self::Oregon => epic!("or"),
            Self::NorthernCalifornia => epic!("ncal"),
            Self::Iowa => epic!("ia"),
            Self::Texas => epic!("tx"),
            Self::Mexico => epic!("mx"),
            Self::Ohio => epic!("oh"),
            Self::Virginia => epic!("va"),
            Self::UnitedKingdom => epic!("gb"),
            Self::France => epic!("fr"),
            Self::Germany => epic!("de"),
            Self::SaoPaulo => epic!("sao"),
            Self::Tokyo => epic!("tok"),
            Self::Sydney => epic!("syd"),
            Self::Bahrain => epic!("bah"),
            Self::Mumbai => epic!("mum"),
            Self::Israel => epic!("il"),
        }
    }
}

/// Independent read-only sections. Each collector must return an error or a
/// missing field rather than substituting false/zero for an unreadable setting.
pub trait DiagnosticSettings {
    fn windows_settings(&mut self) -> Result<WindowsSettings>;
    fn power_details(&mut self) -> Result<PowerDetails>;
    fn background(&mut self) -> Result<Background>;
    fn game(&mut self) -> Result<Game>;
    fn security(&mut self) -> Result<TournamentSecurity>;
    fn optimizer_residue(&mut self) -> Result<OptimizerResidue>;
}
