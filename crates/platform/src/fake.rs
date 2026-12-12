use crate::journal::JournalStore;
use crate::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Failure {
    Read,
    WriteBefore,
    WriteAfter,
    IgnoreWrite,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FakeState {
    pub registry: BTreeMap<RegistryKey, RegistryValue>,
    pub scheme: PowerScheme,
    pub ac_mode: Option<AcPowerMode>,
    pub files: BTreeMap<FileId, FileValue>,
    pub driver: BTreeMap<DriverSetting, DriverValue>,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            registry: BTreeMap::new(),
            scheme: PowerScheme([0; 16]),
            ac_mode: None,
            files: BTreeMap::new(),
            driver: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub struct FakePlatform {
    pub state: FakeState,
    pub installed_schemes: Vec<PowerScheme>,
    pub bcd_timers: BTreeMap<BcdTimer, bool>,
    pub features: BTreeMap<OptionalFeature, bool>,
    pub replies: BTreeMap<EchoEndpoint, Option<u32>>,
    pub net: Vec<NetLink>,
    pub display: Vec<DisplayRefresh>,
    pub gpus: Vec<GpuAdapter>,
    pub events: Vec<SystemEvent>,
    pub utilization: Option<Utilization>,
    pub memory: Vec<MemoryModule>,
    pub disks: Vec<Volume>,
    pub fortnite: bool,
    pub system_info: Option<SystemSnapshot>,
    pub windows_settings: Option<WindowsSettings>,
    pub power_details: Option<PowerDetails>,
    pub background: Option<Background>,
    pub game: Option<Game>,
    pub security: Option<TournamentSecurity>,
    pub optimizer_residue: Option<OptimizerResidue>,
    failures: BTreeMap<(Failure, usize), ()>,
    reads: usize,
    writes: usize,
}

impl FakePlatform {
    /// Match a call number (1-based) relative to now, per read/write stream.
    pub fn fail_on(&mut self, failure: Failure, nth: usize) {
        let offset = if failure == Failure::Read {
            self.reads
        } else {
            self.writes
        };
        self.failures.insert((failure, offset + nth), ());
    }

    #[must_use]
    pub fn writes(&self) -> usize {
        self.writes
    }

    fn read_step(&mut self) -> Result<()> {
        self.reads += 1;
        self.check(Failure::Read, self.reads)
    }

    fn write_step(&mut self, edit: impl FnOnce(&mut FakeState)) -> Result<()> {
        self.writes += 1;
        self.check(Failure::WriteBefore, self.writes)?;
        if self.check(Failure::IgnoreWrite, self.writes).is_ok() {
            edit(&mut self.state);
        }
        self.check(Failure::WriteAfter, self.writes)
    }

    fn check(&mut self, failure: Failure, nth: usize) -> Result<()> {
        if self.failures.remove(&(failure, nth)).is_some() {
            Err(PlatformError::Injected)
        } else {
            Ok(())
        }
    }
}

impl Registry for FakePlatform {
    fn registry_value(&mut self, key: &RegistryKey) -> Result<Option<RegistryValue>> {
        self.read_step()?;
        Ok(self.state.registry.get(key).cloned())
    }
    fn set_registry_value(
        &mut self,
        key: &RegistryKey,
        value: Option<&RegistryValue>,
    ) -> Result<()> {
        self.write_step(|state| match value {
            Some(value) => {
                state.registry.insert(key.clone(), value.clone());
            }
            None => {
                state.registry.remove(key);
            }
        })
    }
}
impl Power for FakePlatform {
    fn active_scheme(&mut self) -> Result<PowerScheme> {
        self.read_step()?;
        Ok(self.state.scheme)
    }
    fn activate_scheme(&mut self, scheme: PowerScheme) -> Result<()> {
        self.write_step(|state| state.scheme = scheme)
    }
    fn scheme_installed(&mut self, scheme: PowerScheme) -> Result<bool> {
        Ok(self.state.scheme == scheme || self.installed_schemes.contains(&scheme))
    }
    fn configured_ac_mode(&mut self) -> Result<AcPowerMode> {
        self.read_step()?;
        self.state.ac_mode.ok_or(PlatformError::Unavailable)
    }
    fn set_configured_ac_mode(&mut self, mode: AcPowerMode) -> Result<()> {
        if self.state.scheme != PowerScheme::BALANCED || self.state.ac_mode.is_none() {
            return Err(PlatformError::Unavailable);
        }
        self.write_step(|state| state.ac_mode = Some(mode))
    }
}
impl Files for FakePlatform {
    fn file(&mut self, id: FileId) -> Result<Option<FileValue>> {
        self.read_step()?;
        Ok(self.state.files.get(&id).cloned())
    }
    fn file_read_only(&mut self, id: FileId) -> Result<Option<bool>> {
        self.read_step()?;
        Ok(self.state.files.get(&id).map(|file| file.read_only))
    }
    fn set_file_read_only(&mut self, id: FileId, read_only: bool) -> Result<()> {
        if !self.state.files.contains_key(&id) {
            return Err(PlatformError::Unavailable);
        }
        self.write_step(|state| {
            if let Some(file) = state.files.get_mut(&id) {
                file.read_only = read_only;
            }
        })
    }
}
impl Bcd for FakePlatform {
    fn timer_override(&mut self, option: BcdTimer) -> Result<Option<bool>> {
        Ok(self.bcd_timers.get(&option).copied())
    }
}
impl NetAdapters for FakePlatform {
    fn links(&mut self) -> Result<Vec<NetLink>> {
        Ok(self.net.clone())
    }
}
impl Display for FakePlatform {
    fn refresh_rates(&mut self) -> Result<Vec<DisplayRefresh>> {
        Ok(self.display.clone())
    }
}
impl GpuDriver for FakePlatform {
    fn adapters(&mut self) -> Result<Vec<GpuAdapter>> {
        Ok(self.gpus.clone())
    }
}
impl OptionalFeatures for FakePlatform {
    fn enabled(&mut self, feature: OptionalFeature) -> Result<bool> {
        self.features
            .get(&feature)
            .copied()
            .ok_or(PlatformError::Unavailable)
    }
}
impl EventLog for FakePlatform {
    fn recent(&mut self, _days: u8) -> Result<Vec<SystemEvent>> {
        Ok(self.events.clone())
    }
}
impl PerfCounters for FakePlatform {
    fn idle_sample(&mut self, _seconds: u8) -> Result<Utilization> {
        self.utilization.clone().ok_or(PlatformError::Unavailable)
    }
}
impl Devices for FakePlatform {
    fn memory_modules(&mut self) -> Result<Vec<MemoryModule>> {
        Ok(self.memory.clone())
    }
}
impl Storage for FakePlatform {
    fn volumes(&mut self) -> Result<Vec<Volume>> {
        Ok(self.disks.clone())
    }
}
impl Processes for FakePlatform {
    fn fortnite_running(&mut self) -> Result<bool> {
        Ok(self.fortnite)
    }
}
impl SystemInfo for FakePlatform {
    fn system(&mut self) -> Result<SystemSnapshot> {
        self.system_info.clone().ok_or(PlatformError::Unavailable)
    }
}
impl DiagnosticSettings for FakePlatform {
    fn windows_settings(&mut self) -> Result<WindowsSettings> {
        self.windows_settings
            .clone()
            .ok_or(PlatformError::Unavailable)
    }
    fn power_details(&mut self) -> Result<PowerDetails> {
        self.power_details.clone().ok_or(PlatformError::Unavailable)
    }
    fn background(&mut self) -> Result<Background> {
        self.background.clone().ok_or(PlatformError::Unavailable)
    }
    fn game(&mut self) -> Result<Game> {
        self.game.clone().ok_or(PlatformError::Unavailable)
    }
    fn security(&mut self) -> Result<TournamentSecurity> {
        self.security.clone().ok_or(PlatformError::Unavailable)
    }
    fn optimizer_residue(&mut self) -> Result<OptimizerResidue> {
        self.optimizer_residue
            .clone()
            .ok_or(PlatformError::Unavailable)
    }
}
impl Icmp for FakePlatform {
    fn open_echo(&mut self, endpoint: EchoEndpoint) -> Result<Box<dyn EchoSeries>> {
        let reply = self
            .replies
            .get(&endpoint)
            .copied()
            .ok_or(PlatformError::Unavailable)?;
        Ok(Box::new(FixedEcho(reply)))
    }
}
struct FixedEcho(Option<u32>);
impl EchoSeries for FixedEcho {
    fn probe(&mut self) -> Result<Option<u32>> {
        Ok(self.0)
    }
}

#[derive(Default)]
pub struct MemoryJournal {
    pub entries: Vec<Vec<u8>>,
    pub fail_next_append: bool,
}

impl JournalStore for MemoryJournal {
    fn records(&self) -> Result<Vec<Vec<u8>>> {
        Ok(self.entries.clone())
    }
    fn append(&mut self, sequence: usize, record: &[u8]) -> Result<()> {
        if std::mem::take(&mut self.fail_next_append) {
            return Err(PlatformError::Injected);
        }
        if sequence != self.entries.len() {
            return Err(PlatformError::SequenceConflict);
        }
        self.entries.push(record.to_vec());
        Ok(())
    }
}

impl DriverProfiles for FakePlatform {
    fn driver_value(&mut self, setting: DriverSetting) -> Result<DriverValue> {
        self.read_step()?;
        self.state
            .driver
            .get(&setting)
            .copied()
            .ok_or(PlatformError::Unavailable)
    }
    fn set_driver_value(
        &mut self,
        setting: DriverSetting,
        expected: DriverValue,
        value: DriverValue,
    ) -> Result<()> {
        if self.state.driver.get(&setting) != Some(&expected) || expected.profile != value.profile {
            return Err(PlatformError::Unavailable);
        }
        self.write_step(|state| {
            state.driver.insert(setting, value);
        })
    }
    fn driver_primary_millihz(&mut self) -> Result<u32> {
        primary_display_refresh(&self.display)
    }
}
