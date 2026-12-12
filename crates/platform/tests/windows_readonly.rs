#![cfg(windows)]

use kadr_platform::{
    Display, EchoEndpoint, EventLog, Icmp, PerfCounters, Power, Processes, Storage, SystemInfo,
    windows::WindowsPlatform,
};

#[test]
fn windows_system_and_power_are_readable() {
    let mut platform = WindowsPlatform::default();
    let system = platform.system().expect("system snapshot");
    assert!(system.windows_build.is_some_and(|build| build >= 22000));
    assert!(system.physical_cores.is_some_and(|cores| cores > 0));
    assert!(system.logical_processors >= system.physical_cores);
    assert!(system.installed_ram_bytes.is_some_and(|bytes| bytes > 0));
    let scheme = platform.active_scheme().expect("active scheme");
    assert_ne!(scheme.0, [0; 16]);
    assert!(platform.scheme_installed(scheme).expect("scheme list"));
    // Configured mode can be unavailable on a Server or an unsupported plan.
    let _ = platform.configured_ac_mode();
    let _ = platform.refresh_rates(); // CI can be headless.
    let volumes = platform.volumes().expect("system volume");
    assert!(
        volumes
            .iter()
            .any(|volume| volume.is_system && volume.total_bytes > Some(0))
    );
}

#[test]
fn windows_event_query_and_idle_sample_do_not_modify_system() {
    let mut platform = WindowsPlatform::default();
    assert!(!platform.fortnite_running().expect("process list"));
    let sample = platform.idle_sample(1).expect("idle sample");
    assert!(sample.memory_percent.is_some_and(|percent| percent <= 100));
    if platform.system().expect("system").logical_processors <= Some(64) {
        assert!(sample.cpu_percent.is_some_and(|percent| percent <= 100));
    }
    let events = platform
        .recent(1)
        .expect("filter and read System event log");
    assert!(
        events
            .iter()
            .all(|e| !e.provider.is_empty() && e.id != 0 && e.unix_ms != 0)
    );
}

#[test]
fn windows_ipv4_icmp_loopback() {
    let mut platform = WindowsPlatform::default();
    assert!(
        platform
            .open_echo(EchoEndpoint::Loopback)
            .expect("open ICMP series")
            .probe()
            .expect("ICMP request")
            .is_some()
    );
}

#[test]
fn windows_network_and_servicing_are_observed_without_changing_settings() {
    use kadr_platform::{
        Bcd, BcdTimer, DiagnosticSettings, LinkMedium, NetAdapters, OptionalFeature,
        OptionalFeatures, PlatformError,
    };
    let mut platform = WindowsPlatform::default();
    let links = platform.links().expect("local adapter and route tables");
    assert!(
        links
            .iter()
            .all(|link| link.medium != Some(LinkMedium::Other) || link.negotiated_mbps.is_none())
    );
    let _ = platform.security().expect("partial tournament observation");
    let _ = platform.timer_override(BcdTimer::UsePlatformClock); // Store can be unavailable on a hosted VM.
    match platform.enabled(OptionalFeature::VirtualMachinePlatform) {
        Ok(_) | Err(PlatformError::Unavailable) => {} // Server images need not offer the feature.
        Err(error) => panic!("unexpected DISM result: {error}"),
    }
}
