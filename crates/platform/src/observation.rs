use serde::{Deserialize, Serialize};

macro_rules! observations {
    ($($name:ident { $($field:ident: $ty:ty),* $(,)? })*) => { $(
        #[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
        #[serde(default)]
        #[derive(Default)]
        pub struct $name { $(pub $field: $ty),* }
    )* };
}
macro_rules! choices {
    ($($name:ident { $($variant:ident),+ $(,)? })*) => { $(
        #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    )* };
}

choices! {
    GpuClass { Integrated, Discrete }
    GraphicsPreference { Default, PowerSaving, HighPerformance }
    PowerPlan { Saver, Balanced, HighPerformance, Ultimate, Custom }
    PowerMode { BestEfficiency, Balanced, BestPerformance }
    AcSource { Ac, Battery }
    MemoryKind { Ddr4, Ddr5, Other }
    StorageMedium { Ssd, Hdd, Other }
    Health { Healthy, Warning, Unhealthy }
    LinkMedium { Ethernet, Wifi, Other }
    WifiBand { Ghz2_4, Ghz5, Ghz6, Other }
    WindowMode { Fullscreen, Borderless, Windowed }
    Renderer { Performance, DirectX11, DirectX12, Other }
    Tpm { Ready2, NotReady2, Present2, Earlier, Absent }
}

observations! {
    Resolution { width: u32, height: u32 }
    NetLink {
        default_route: bool, medium: Option<LinkMedium>, negotiated_mbps: Option<u64>,
        max_supported_mbps: Option<u64>, wifi_band: Option<WifiBand>,
        wifi_channel: Option<u32>, wifi_signal_percent: Option<u8>,
        eee_enabled: Option<bool>, device_power_saving: Option<bool>,
        background_bytes_per_second: Option<u64>,
    }
    LocalLink {
        medium: Option<LinkMedium>, receive_mbps: Option<u64>, transmit_mbps: Option<u64>,
        wifi_band: Option<WifiBand>, wifi_channel: Option<u32>, wifi_signal_percent: Option<u8>,
        traffic_bytes_per_second: Option<u64>,
    }
    // Gateway data comes ONLY from an explicit ping test, never from Check PC.
    GatewaySample { received: u32, sent: u32, jitter_ms: Option<u32> }
    DisplayRefresh {
        current_millihz: Option<u32>, max_at_current_resolution_millihz: Option<u32>,
        current_resolution: Option<Resolution>, native_resolution: Option<Resolution>,
        adapter_class: Option<GpuClass>, primary: bool, dynamic_refresh: Option<bool>,
    }
    DriverProfile {
        forces_vsync: Option<bool>, frame_cap_fps: Option<u32>,
        prefers_max_power: Option<bool>, shader_cache_enabled: Option<bool>,
        instant_replay_enabled: Option<bool>,
    }
    GpuAdapter {
        vendor_id: Option<u16>, model: Option<String>, class: Option<GpuClass>,
        dedicated_bytes: Option<u64>, driver_version: Option<String>,
        driver_date_unix_ms: Option<u64>, negotiated_pcie_lanes_under_load: Option<u8>,
        max_pcie_lanes: Option<u8>, fortnite_selected: Option<bool>,
        profile: DriverProfile,
    }
    Utilization { cpu_percent: Option<u8>, memory_percent: Option<u8>, processes: Vec<ProcessLoad> }
    // Only a basename, never a command line, account, PID, or executable path.
    // Report rendering must omit free-form image names in exported text.
    ProcessLoad { image_name: String, cpu_percent: Option<u8>, working_set_bytes: Option<u64> }
    MemoryModule { bytes: Option<u64>, configured_mt_s: Option<u32>, kind: Option<MemoryKind> }
    Volume {
        total_bytes: Option<u64>, free_bytes: Option<u64>, medium: Option<StorageMedium>,
        health: Option<Health>, trim_enabled: Option<bool>, is_system: bool, has_fortnite: bool,
    }
    SystemSnapshot {
        windows_build: Option<u32>, cpu_model: Option<String>, physical_cores: Option<u16>,
        logical_processors: Option<u16>, uptime_seconds: Option<u64>, installed_ram_bytes: Option<u64>,
        laptop: Option<bool>, source: Option<AcSource>,
    }
    WindowsSettings {
        game_mode: Option<bool>, background_capture: Option<bool>, saver: Option<bool>,
        update_reboot_pending: Option<bool>, update_downloading: Option<bool>,
        vpn_active: Option<bool>, proxy_active: Option<bool>, pagefile_enabled: Option<bool>,
    }
    PowerDetails { plan: Option<PowerPlan>, ac_mode: Option<PowerMode>, ac_cpu_max_percent: Option<u8> }
    Background {
        enabled_startup_count: Option<u32>, running_overlay_count: Option<u32>,
        busy_monitoring_utility_count: Option<u32>, active_launcher_download_count: Option<u32>,
        third_party_antivirus_present: Option<bool>,
    }
    Game {
        installed: Option<bool>, vsync: Option<bool>, fps_cap_millifps: Option<u32>,
        window_mode: Option<WindowMode>, renderer: Option<Renderer>, ini_read_only: Option<bool>,
        gpu_preference: Option<GraphicsPreference>, compatibility_flags: Option<bool>,
    }
    TournamentSecurity { secure_boot: Option<bool>, tpm: Option<Tpm>, iommu: Option<bool> }
    // Positive means the collector verified the setting is non-default against
    // a supported baseline. Missing or unverified baselines stay unknown.
    OptimizerResidue {
        mmcss_overrides: Option<bool>, priority_separation_override: Option<bool>,
        memory_manager_overrides: Option<bool>, global_timer_resolution_override: Option<bool>,
        fortnite_ifeo_overrides: Option<bool>, tcp_ack_overrides: Option<bool>,
        fortnite_qos_policy: Option<bool>, tcp_autotuning_not_normal: Option<bool>,
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SystemEvent {
    pub provider: String,
    pub id: u32,
    pub unix_ms: u64,
}
