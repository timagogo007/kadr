use super::events::{Class, classify};
use super::thresholds::*;
use super::*;
use kadr_platform::*;

pub struct Rule {
    pub id: &'static str,
    pub group: Group,
    pub severity: Severity,
    pub guide: Option<&'static str>,
    condition: fn(&Snapshot) -> Outcome,
}

impl Rule {
    pub fn evaluate(&self, snapshot: &Snapshot) -> Check {
        let automatic_tweak = match self.id {
            "gpu.power_mode" => Some("nv.power_max"),
            "gpu.vsync" => Some("nv.vsync_app"),
            "gpu.frame_cap" => Some("nv.frame_limit_fix"),
            "fn.ini_readonly" => Some("fn.ini_readonly_fix"),
            _ => None,
        };
        let automatic_tweak = automatic_tweak.filter(|id| {
            matches!(
                snapshot.tweaks.get(*id),
                Some(TweakStatus::NotApplied | TweakStatus::Partial)
            )
        });
        Check {
            id: self.id.into(),
            group: self.group,
            severity: self.severity,
            remedy: if let Some(id) = automatic_tweak {
                Remedy::Tweak(id.into())
            } else {
                self.guide
                    .map_or(Remedy::None, |id| Remedy::Guide(id.into()))
            },
            outcome: (self.condition)(snapshot),
        }
    }
}

macro_rules! rules {
    ($($id:literal, $group:ident, $severity:ident, $guide:ident, |$s:ident| $condition:expr;)*) => {
        pub static RULES: &[Rule] = &[$(Rule {
            id: $id, group: Group::$group, severity: Severity::$severity,
            guide: rules!(@guide $guide $id),
            condition: |$s| $condition,
        }),*];
    };
    (@guide guide $id:literal) => { Some($id) };
    (@guide observe $id:literal) => { None };
}

rules! {
    "win.game_mode", Windows, WorthFixing, guide, |s| flag(s.windows.value().and_then(|x| x.game_mode).map(|x| !x));
    "win.capture", Windows, WorthFixing, guide, |s| flag(s.windows.value().and_then(|x| x.background_capture));
    "win.refresh", Windows, Problem, guide, |s| every(&s.displays, |d, _| refresh(d));
    "win.native_resolution", Windows, WorthFixing, guide, |s| every(&s.displays, |d, _| measured(|| {
        let current = d.current_resolution.clone()?;
        let native = d.native_resolution.clone()?;
        Some((current != native, Fact::Resolutions { current, native }))
    }));
    "win.graphics_preference", Windows, Problem, guide, |s| with_discrete(s, || match s.game.value().and_then(|g| g.installed) {
        Some(false) => Outcome::NotApplicable,
        _ => flag(any_known(
            s.game.value().and_then(|g| g.gpu_preference).map(|p| p == GraphicsPreference::PowerSaving),
            selected_gpu(s).and_then(|g| g.class).map(|class| class == GpuClass::Integrated),
        )),
    });
    "win.energy_saver", Windows, WorthFixing, guide, |s| flag(s.windows.value().and_then(|x| x.saver));
    "win.update_reboot", Windows, GoodToKnow, guide, |s| flag(s.windows.value().and_then(|x| x.update_reboot_pending));
    "win.update_downloading", Windows, WorthFixing, guide, |s| flag(s.windows.value().and_then(|x| x.update_downloading));
    "win.uptime", Windows, GoodToKnow, guide, |s| measured(|| {
        let seconds = s.system.value()?.uptime_seconds?;
        value(seconds > UPTIME_SECONDS, seconds / DAY_SECONDS, Unit::Days)
    });
    "win.compatibility", Windows, WorthFixing, guide, |s| game(s, |g| flag(g.compatibility_flags));
    "gpu.driver_age", Graphics, GoodToKnow, guide, |s| every(&s.gpus, |g, _| measured(|| {
        let age_ms = s.captured_at_unix_ms.checked_sub(g.driver_date_unix_ms?)?;
        value(age_ms > DRIVER_AGE_MS, age_ms / DAY_MS, Unit::Days)
    }));
    "gpu.display_wiring", Graphics, GoodToKnow, guide, |s| with_discrete(s, || match s.system.value().and_then(|sys| sys.laptop) {
        Some(false) => every(&s.displays, |d, _| flag(d.adapter_class.map(|x| x == GpuClass::Integrated))),
        Some(true) => Outcome::NotApplicable,
        None => Outcome::Unknown,
    });
    "gpu.pcie_width", Graphics, WorthFixing, guide, |s| every(&s.gpus, |g, _| match g.class {
        Some(GpuClass::Discrete) => measured(|| {
            let actual = g.negotiated_pcie_lanes_under_load?;
            let max = g.max_pcie_lanes?;
            (actual > 0 && max >= actual).then(|| (actual < max, cmp(actual, max, Unit::Lanes)))
        }),
        Some(GpuClass::Integrated) => Outcome::NotApplicable,
        None => Outcome::Unknown,
    });
    "gpu.vsync", Graphics, WorthFixing, guide, |s| flag(profile(s).and_then(|p| p.forces_vsync));
    "gpu.frame_cap", Graphics, WorthFixing, guide, |s| measured(|| {
        let cap = u64::from(profile(s)?.frame_cap_fps?) * 1_000;
        if cap == 0 { return value(false, cap, Unit::Millifps); }
        let target = u64::from(primary_refresh(s)?);
        Some((cap + u64::from(FPS_CAP_TOLERANCE_MILLI) < target, cmp(cap, target, Unit::Millifps)))
    });
    "gpu.power_mode", Graphics, GoodToKnow, guide, |s| flag(profile(s).and_then(|p| p.prefers_max_power).map(|x| !x));
    "gpu.shader_cache", Graphics, WorthFixing, guide, |s| flag(profile(s).and_then(|p| p.shader_cache_enabled).map(|x| !x));
    "gpu.replay", Graphics, WorthFixing, guide, |s| every(&s.gpus, |g, _| flag(g.profile.instant_replay_enabled));
    "gpu.vram", Graphics, WorthFixing, guide, |s| dx12(s, |g| measured(|| {
        let vram = g.dedicated_bytes?;
        value(vram < VRAM_BYTES_WARN, vram, Unit::Bytes)
    }));
    "gpu.display_events", Graphics, WorthFixing, guide, |s| event_check(s, Class::DisplayReset);
    "gpu.nvidia_events", Graphics, GoodToKnow, guide, |s| event_check(s, Class::NvidiaDriver);
    "power.plan", Power, GoodToKnow, guide, |s| flag(s.system.value().and_then(|sys| sys.laptop).and_then(|laptop| {
        let plan = s.power.value()?.plan?;
        if plan == PowerPlan::Balanced && !laptop { return s.power.value()?.ac_mode.map(|mode| mode != PowerMode::BestPerformance); }
        Some(plan == PowerPlan::Saver)
    }));
    "power.cpu_max", Power, WorthFixing, guide, |s| measured(|| {
        let x = percent(s.power.value()?.ac_cpu_max_percent?)?;
        Some((x < CPU_MAX_PERCENT, cmp(x, CPU_MAX_PERCENT, Unit::Percent)))
    });
    "power.battery", Power, WorthFixing, guide, |s| flag(s.system.value().and_then(|sys| {
        if sys.laptop? { return sys.source.map(|source| source == AcSource::Battery); }
        Some(false)
    }));
    "power.idle_cpu", Power, WorthFixing, guide, |s| measured(|| {
        let x = percent(s.idle.value()?.cpu_percent?)?;
        value(x > IDLE_CPU_PERCENT, x.into(), Unit::Percent)
    });
    "power.whea_events", Power, WorthFixing, guide, |s| event_check(s, Class::Whea);
    "power.reboots", Power, WorthFixing, guide, |s| event_check(s, Class::UnexpectedReboot);
    "power.bugchecks", Power, WorthFixing, guide, |s| event_check(s, Class::BugCheck);
    "mem.capacity", MemoryAndDisk, WorthFixing, guide, |s| measured(|| {
        let bytes = s.system.value()?.installed_ram_bytes.filter(|&x| x > 0)?;
        Some((bytes < RAM_BYTES, cmp(bytes, RAM_BYTES, Unit::Bytes)))
    });
    "mem.one_module", MemoryAndDisk, GoodToKnow, guide, |s| measured(|| {
        let count = s.memory.value()?.len() as u64;
        (count > 0).then_some( (count == 1, Fact::Value { value: count, unit: Unit::Count }))
    });
    "mem.base_speed", MemoryAndDisk, GoodToKnow, guide, |s| every(&s.memory, |m, _| measured(|| {
        let speed = m.configured_mt_s.filter(|&x| x > 0)?;
        let base = match m.kind? { MemoryKind::Ddr4 => DDR4_BASE.contains(&speed), MemoryKind::Ddr5 => speed == DDR5_BASE, MemoryKind::Other => false };
        value(base, speed.into(), Unit::MtPerSecond)
    }));
    "mem.idle", MemoryAndDisk, WorthFixing, guide, |s| measured(|| {
        let x = percent(s.idle.value()?.memory_percent?)?;
        value(x > IDLE_MEMORY_PERCENT, x.into(), Unit::Percent)
    });
    "mem.pagefile", MemoryAndDisk, Problem, guide, |s| flag(s.windows.value().and_then(|x| x.pagefile_enabled).map(|x| !x));
    "disk.hdd", MemoryAndDisk, WorthFixing, guide, |s| game(s, |_| every(&s.volumes, |v, _| {
        if v.has_fortnite { flag(v.medium.map(|m| m == StorageMedium::Hdd)) } else { Outcome::NotApplicable }
    }));
    "disk.space", MemoryAndDisk, WorthFixing, guide, |s| every(&s.volumes, |v, index| {
        if v.is_system || v.has_fortnite { measured(|| {
            let free = v.free_bytes?;
            let total = v.total_bytes?;
            (total > 0 && free <= total).then(|| (u128::from(free) * 100 < u128::from(total) * FREE_SPACE_PERCENT || free < FREE_SPACE_BYTES,
                Fact::Space { index, free_bytes: free, total_bytes: total }))
        }) } else { Outcome::NotApplicable }
    });
    "disk.trim", MemoryAndDisk, WorthFixing, guide, |s| every(&s.volumes, |v, _| match v.medium {
        Some(StorageMedium::Ssd) => flag(v.trim_enabled.map(|x| !x)),
        Some(_) => Outcome::NotApplicable,
        None => Outcome::Unknown,
    });
    "disk.health", MemoryAndDisk, Problem, guide, |s| every(&s.volumes, |v, _| flag(v.health.map(|x| x != Health::Healthy)));
    "disk.events", MemoryAndDisk, WorthFixing, guide, |s| event_check(s, Class::Storage);
    "background.startup", Background, GoodToKnow, guide, |s| measured(|| {
        let n = s.background.value()?.enabled_startup_count?;
        value(n > STARTUP_COUNT, n.into(), Unit::Count)
    });
    "background.overlays", Background, GoodToKnow, guide, |s| count(s.background.value().and_then(|b| b.running_overlay_count));
    "background.utilities", Background, WorthFixing, guide, |s| count(s.background.value().and_then(|b| b.busy_monitoring_utility_count));
    "background.downloads", Background, WorthFixing, guide, |s| count(s.background.value().and_then(|b| b.active_launcher_download_count));
    "background.antivirus", Background, GoodToKnow, observe, |s| flag(s.background.value().and_then(|x| x.third_party_antivirus_present));
    "net.ethernet_speed", Network, WorthFixing, guide, |s| links(s, LinkMedium::Ethernet, |l| measured(|| {
        let fast = l.max_supported_mbps?;
        let actual = l.negotiated_mbps.filter(|&x| x > 0)?;
        Some((fast >= ETHERNET_GIGABIT_MBPS && actual <= ETHERNET_SLOW_MBPS, cmp(actual, fast, Unit::MegabitsPerSecond)))
    }));
    "net.wifi_band", Network, GoodToKnow, guide, |s| links(s, LinkMedium::Wifi, |l| flag(l.wifi_band.map(|x| x == WifiBand::Ghz2_4)));
    "net.wifi_signal", Network, WorthFixing, guide, |s| links(s, LinkMedium::Wifi, |l| measured(|| {
        let x = percent(l.wifi_signal_percent?)?;
        value(x < WIFI_SIGNAL_PERCENT, x.into(), Unit::Percent)
    }));
    "net.gateway", Network, WorthFixing, guide, |s| measured(|| {
        let x = s.gateway.value()?;
        // A gateway may ignore ICMP. No replies is inconclusive here.
        if x.received == 0 || x.received > x.sent { return None; }
        let issue = x.received < x.sent || x.jitter_ms? > GATEWAY_JITTER_MS;
        Some((issue, Fact::Gateway { sent: x.sent, received: x.received, jitter_ms: x.jitter_ms }))
    });
    "net.vpn_proxy", Network, GoodToKnow, guide, |s| flag(s.windows.value().and_then(|x| any_known(x.vpn_active, x.proxy_active)));
    "net.eee", Network, GoodToKnow, guide, |s| links(s, LinkMedium::Ethernet, |l| flag(l.eee_enabled));
    "net.power_saving", Network, GoodToKnow, guide, |s| every(&s.network, |l, _| if l.default_route { flag(l.device_power_saving) } else { Outcome::NotApplicable });
    "net.traffic", Network, WorthFixing, guide, |s| every(&s.network, |l, _| if l.default_route { measured(|| {
        let x = l.background_bytes_per_second?;
        value(x >= BACKGROUND_BYTES_PER_SECOND, x, Unit::BytesPerSecond)
    }) } else { Outcome::NotApplicable });
    "fn.vsync", Game, WorthFixing, guide, |s| game(s, |g| flag(g.vsync));
    "fn.fps_cap", Game, GoodToKnow, guide, |s| game(s, |g| measured(|| {
        let cap = g.fps_cap_millifps?;
        if cap == 0 { return value(false, 0, Unit::Millifps); } // Uncapped is a deliberate choice.
        let hz = primary_refresh(s)?;
        Some((cap.abs_diff(hz) > FPS_CAP_TOLERANCE_MILLI, cmp(cap, hz, Unit::Millifps)))
    }));
    "fn.window_mode", Game, GoodToKnow, guide, |s| game(s, |g| flag(g.window_mode.map(|x| x == WindowMode::Windowed)));
    "fn.heavy_renderer", Game, WorthFixing, guide, |s| dx12(s, |g| flag(g.class.map(|c| c == GpuClass::Integrated)));
    "fn.ini_readonly", Game, WorthFixing, guide, |s| game(s, |g| flag(g.ini_read_only));
    "fn.missing", Game, GoodToKnow, guide, |s| flag(s.game.value().and_then(|x| x.installed).map(|x| !x));
    "residue.bcd", OtherOptimizers, WorthFixing, guide, |s| merge(BCD_TIMERS.iter().map(|id| match s.bcd_timers.get(id).and_then(Readout::value) {
        Some(v) => flag(Some(v.is_some())), None => Outcome::Unknown,
    }));
    "residue.mmcss", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.mmcss_overrides));
    "residue.priority", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.priority_separation_override));
    "residue.memory", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.memory_manager_overrides));
    "residue.timer", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.global_timer_resolution_override));
    "residue.ifeo", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.fortnite_ifeo_overrides));
    "residue.tcp", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.tcp_ack_overrides));
    "residue.qos", OtherOptimizers, GoodToKnow, guide, |s| flag(s.residue.value().and_then(|r| r.fortnite_qos_policy));
    "residue.autotuning", OtherOptimizers, WorthFixing, guide, |s| flag(s.residue.value().and_then(|r| r.tcp_autotuning_not_normal));
    "residue.power_plan", OtherOptimizers, GoodToKnow, guide, |s| flag(s.power.value().and_then(|p| p.plan).map(|x| x == PowerPlan::Custom));
    "tournament.secure_boot", Tournament, GoodToKnow, observe, |s| flag(s.security.value().and_then(|x| x.secure_boot).map(|x| !x));
    "tournament.tpm", Tournament, GoodToKnow, observe, |s| match s.security.value().and_then(|x| x.tpm) {
        Some(state @ Tpm::Ready2) => Outcome::Healthy(vec![Fact::Tpm { state }]),
        Some(Tpm::Present2) => Outcome::Unknown, // Version is not a readiness test.
        Some(state) => Outcome::finding(Fact::Tpm { state }),
        None => Outcome::Unknown,
    };
    "tournament.iommu", Tournament, GoodToKnow, observe, |s| flag(s.security.value().and_then(|x| x.iommu).map(|x| !x));
}

fn flag(condition: Option<bool>) -> Outcome {
    measured(|| condition.map(|issue| (issue, Fact::Flag)))
}

fn measured(fact: impl FnOnce() -> Option<(bool, Fact)>) -> Outcome {
    match fact() {
        Some((true, fact)) => Outcome::finding(fact),
        Some((false, _)) => Outcome::healthy(),
        None => Outcome::Unknown,
    }
}

fn cmp(actual: impl Into<u64>, reference: impl Into<u64>, unit: Unit) -> Fact {
    Fact::Comparison {
        actual: actual.into(),
        reference: reference.into(),
        unit,
    }
}

fn value(issue: bool, value: u64, unit: Unit) -> Option<(bool, Fact)> {
    Some((issue, Fact::Value { value, unit }))
}

fn count(n: Option<u32>) -> Outcome {
    measured(|| {
        let n = n?;
        value(n > 0, n.into(), Unit::Count)
    })
}

fn percent(x: u8) -> Option<u8> {
    (x <= 100).then_some(x)
}

fn any_known(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

fn every<T>(data: &Readout<Vec<T>>, mut f: impl FnMut(&T, usize) -> Outcome) -> Outcome {
    match data.value() {
        Some(items) if !items.is_empty() => merge(items.iter().enumerate().map(|(i, x)| f(x, i))),
        _ => Outcome::Unknown,
    }
}

fn merge(checks: impl IntoIterator<Item = Outcome>) -> Outcome {
    let mut found = Vec::new();
    let mut unknown = false;
    let mut healthy = false;
    for check in checks {
        match check {
            Outcome::Finding(mut facts) => found.append(&mut facts),
            Outcome::Unknown => unknown = true,
            Outcome::Healthy(_) => healthy = true,
            Outcome::NotApplicable => (),
        }
    }
    if !found.is_empty() {
        Outcome::Finding(found)
    } else if unknown {
        Outcome::Unknown
    } else if healthy {
        Outcome::healthy()
    } else {
        Outcome::NotApplicable
    }
}

fn game(s: &Snapshot, f: impl FnOnce(&kadr_platform::Game) -> Outcome) -> Outcome {
    match s.game.value() {
        Some(g) if g.installed == Some(true) => f(g),
        Some(g) if g.installed == Some(false) => Outcome::NotApplicable,
        _ => Outcome::Unknown,
    }
}

fn links(s: &Snapshot, medium: LinkMedium, f: impl Fn(&NetLink) -> Outcome) -> Outcome {
    every(&s.network, |l, _| match (l.default_route, l.medium) {
        (true, Some(m)) if m == medium => f(l),
        (true, None) => Outcome::Unknown,
        _ => Outcome::NotApplicable,
    })
}

fn profile(s: &Snapshot) -> Option<&DriverProfile> {
    s.nvidia_profile
        .value()
        .or_else(|| selected_gpu(s).map(|adapter| &adapter.profile))
}

fn selected_gpu(s: &Snapshot) -> Option<&GpuAdapter> {
    let mut selected = s
        .gpus
        .value()?
        .iter()
        .filter(|g| g.fortnite_selected == Some(true));
    let g = selected.next()?;
    selected.next().is_none().then_some(g)
}

fn with_discrete(s: &Snapshot, f: impl FnOnce() -> Outcome) -> Outcome {
    let Some(gpus) = s.gpus.value() else {
        return Outcome::Unknown;
    };
    if gpus.iter().any(|g| g.class == Some(GpuClass::Discrete)) {
        return f();
    }
    if gpus.is_empty() || gpus.iter().any(|g| g.class.is_none()) {
        Outcome::Unknown
    } else {
        Outcome::NotApplicable
    }
}

fn dx12(s: &Snapshot, f: impl FnOnce(&GpuAdapter) -> Outcome) -> Outcome {
    game(s, |g| match g.renderer {
        Some(Renderer::DirectX12) => selected_gpu(s).map_or(Outcome::Unknown, f),
        Some(_) => Outcome::NotApplicable,
        None => Outcome::Unknown,
    })
}

fn primary_refresh(s: &Snapshot) -> Option<u32> {
    primary_display_refresh(s.displays.value()?).ok()
}

fn refresh(d: &DisplayRefresh) -> Outcome {
    match d.dynamic_refresh {
        Some(true) => Outcome::NotApplicable,
        None => Outcome::Unknown,
        Some(false) => measured(|| {
            let actual = d.current_millihz?;
            let max = d.max_at_current_resolution_millihz?;
            (actual > 0 && max > 0 && actual <= max.saturating_add(REFRESH_TOLERANCE_MILLI)).then(
                || {
                    (
                        max.saturating_sub(actual) > REFRESH_TOLERANCE_MILLI,
                        cmp(actual, max, Unit::Millihertz),
                    )
                },
            )
        }),
    }
}

fn event_check(s: &Snapshot, class: Class) -> Outcome {
    let Some(events) = s.events.value() else {
        return Outcome::Unknown;
    };
    let now = s.captured_at_unix_ms;
    let first = now.saturating_sub(u64::from(EVENT_DAYS) * DAY_MS);
    let (count, last) = events
        .iter()
        .filter(|e| (first..=now).contains(&e.unix_ms) && classify(e) == Some(class))
        .fold((0, 0), |(count, last), e| (count + 1, last.max(e.unix_ms)));
    if count == 0 {
        Outcome::healthy()
    } else {
        Outcome::finding(Fact::EventCount {
            count,
            last_unix_ms: last,
            days: EVENT_DAYS,
        })
    }
}
