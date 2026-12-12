use crate::catalog::{Catalog, Kind};
use crate::engine::{Engine, State};
use kadr_platform::journal::JournalStore;
use kadr_platform::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SNAPSHOT_SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    #[default]
    NotCollected,
    Unavailable,
    AccessDenied,
    InvalidData,
    ReadFailed,
    GameRunning,
}

impl From<PlatformError> for Missing {
    fn from(error: PlatformError) -> Self {
        match error {
            PlatformError::Unavailable => Self::Unavailable,
            PlatformError::AccessDenied => Self::AccessDenied,
            PlatformError::GameRunning => Self::GameRunning,
            PlatformError::InvalidValue => Self::InvalidData,
            _ => Self::ReadFailed,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
pub enum Readout<T> {
    Known(T),
    Missing(Missing),
}

impl<T> Default for Readout<T> {
    fn default() -> Self {
        Self::Missing(Missing::NotCollected)
    }
}

impl<T> From<kadr_platform::Result<T>> for Readout<T> {
    fn from(result: kadr_platform::Result<T>) -> Self {
        match result {
            Ok(value) => Self::Known(value),
            Err(error) => Self::Missing(error.into()),
        }
    }
}

impl<T> Readout<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Known(value) => Some(value),
            Self::Missing(_) => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum TweakStatus {
    Applied,
    NotApplied,
    Partial,
    Drifted,
    Manual,
    Unavailable(Missing),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Snapshot {
    pub schema: u32,
    pub captured_at_unix_ms: u64,
    #[serde(default)]
    pub system: Readout<SystemSnapshot>,
    #[serde(default)]
    pub windows: Readout<WindowsSettings>,
    #[serde(default)]
    pub power: Readout<PowerDetails>,
    #[serde(default)]
    pub displays: Readout<Vec<DisplayRefresh>>,
    #[serde(default)]
    pub gpus: Readout<Vec<GpuAdapter>>,
    #[serde(default)]
    pub nvidia_profile: Readout<DriverProfile>,
    #[serde(default)]
    pub memory: Readout<Vec<MemoryModule>>,
    #[serde(default)]
    pub volumes: Readout<Vec<Volume>>,
    #[serde(default)]
    pub background: Readout<Background>,
    #[serde(default)]
    pub idle: Readout<Utilization>,
    #[serde(default)]
    pub fortnite_running: Readout<bool>,
    #[serde(default)]
    pub game: Readout<Game>,
    #[serde(default)]
    pub network: Readout<Vec<NetLink>>,
    #[serde(default)]
    pub gateway: Readout<GatewaySample>,
    #[serde(default)]
    pub events: Readout<Vec<SystemEvent>>,
    #[serde(default)]
    pub security: Readout<TournamentSecurity>,
    #[serde(default)]
    pub residue: Readout<OptimizerResidue>,
    #[serde(default)]
    pub bcd_timers: BTreeMap<BcdTimer, Readout<Option<bool>>>,
    #[serde(default)]
    pub tweaks: BTreeMap<String, TweakStatus>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            schema: SNAPSHOT_SCHEMA,
            captured_at_unix_ms: 0,
            system: Default::default(),
            windows: Default::default(),
            power: Default::default(),
            displays: Default::default(),
            gpus: Default::default(),
            nvidia_profile: Default::default(),
            memory: Default::default(),
            volumes: Default::default(),
            background: Default::default(),
            idle: Default::default(),
            fortnite_running: Default::default(),
            game: Default::default(),
            network: Default::default(),
            gateway: Default::default(),
            events: Default::default(),
            security: Default::default(),
            residue: Default::default(),
            bcd_timers: Default::default(),
            tweaks: Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    System,
    Graphics,
    MemoryAndStorage,
    Background,
    GameAndNetwork,
    EventsAndSecurity,
    Catalog,
}

pub const BCD_TIMERS: [BcdTimer; 3] = [
    BcdTimer::UsePlatformClock,
    BcdTimer::UsePlatformTick,
    BcdTimer::DisableDynamicTick,
];

pub trait DiagnosticPlatform:
    SystemInfo
    + DiagnosticSettings
    + Display
    + GpuDriver
    + Devices
    + Storage
    + Processes
    + PerfCounters
    + NetAdapters
    + EventLog
    + Bcd
    + MutationPlatform
{
}
impl<T> DiagnosticPlatform for T where
    T: SystemInfo
        + DiagnosticSettings
        + Display
        + GpuDriver
        + Devices
        + Storage
        + Processes
        + PerfCounters
        + NetAdapters
        + EventLog
        + Bcd
        + MutationPlatform
{
}

/// Synchronous, read-only worker. Call on a background thread (one per scan),
/// not the UI thread. Missing sections do not stop the other steps. No ICMP,
/// update requests, benchmark, journal recovery, or other writes occur here.
pub fn collect(
    platform: &mut impl DiagnosticPlatform,
    journal: &mut impl JournalStore,
    catalog: &Catalog,
    captured_at_unix_ms: u64,
    mut progress: impl FnMut(Step),
) -> Snapshot {
    use super::thresholds::{EVENT_DAYS, IDLE_SECONDS};
    progress(Step::System);
    let system = platform.system().into();
    let windows = platform.windows_settings().into();
    let power = platform.power_details().into();
    progress(Step::Graphics);
    let displays = platform.refresh_rates().into();
    let gpus = platform.adapters().into();
    let nvidia_profile = platform.nvidia_profile().into();
    progress(Step::MemoryAndStorage);
    let memory = platform.memory_modules().into();
    let volumes = platform.volumes().into();
    progress(Step::Background);
    let background = platform.background().into();
    let fortnite_running = Readout::from(platform.fortnite_running());
    let idle = match fortnite_running {
        Readout::Known(false) => platform.idle_sample(IDLE_SECONDS).into(),
        Readout::Known(true) => Readout::Missing(Missing::GameRunning),
        Readout::Missing(reason) => Readout::Missing(reason),
    };
    progress(Step::GameAndNetwork);
    let game = platform.game().into();
    let network = platform.links().into();
    progress(Step::EventsAndSecurity);
    let events = platform.recent(EVENT_DAYS).into();
    let security = platform.security().into();
    let residue = platform.optimizer_residue().into();
    let bcd_timers = BCD_TIMERS
        .into_iter()
        .map(|id| (id, platform.timer_override(id).into()))
        .collect();
    progress(Step::Catalog);
    let mut snapshot = Snapshot {
        captured_at_unix_ms,
        system,
        windows,
        power,
        displays,
        gpus,
        nvidia_profile,
        memory,
        volumes,
        background,
        idle,
        fortnite_running,
        game,
        network,
        events,
        security,
        residue,
        bcd_timers,
        ..Snapshot::default()
    };
    refresh_tweak_status(&mut snapshot, platform, journal, catalog);
    snapshot
}

/// Refresh only catalog observations after a verified write; leave scan facts intact.
pub fn refresh_tweak_status(
    snapshot: &mut Snapshot,
    platform: &mut impl MutationPlatform,
    journal: &mut impl JournalStore,
    catalog: &Catalog,
) {
    let mut engine = Engine::new(platform, journal, catalog);
    snapshot.tweaks = engine
        .inspect_catalog()
        .into_iter()
        .map(|(tweak, preview)| {
            let state = match preview {
                Ok(p) => match p.state {
                    State::Applied => TweakStatus::Applied,
                    State::NotApplied => TweakStatus::NotApplied,
                    State::Partial => TweakStatus::Partial,
                    State::Drifted => TweakStatus::Drifted,
                    State::Unavailable => TweakStatus::Unavailable(
                        p.unavailable.map_or(Missing::Unavailable, Missing::from),
                    ),
                },
                Err(_) if tweak.kind != Kind::Auto => TweakStatus::Manual,
                Err(_) => TweakStatus::Unavailable(Missing::ReadFailed),
            };
            (tweak.id.to_string(), state)
        })
        .collect();
}
