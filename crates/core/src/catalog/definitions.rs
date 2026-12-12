use super::{Effect, Flag, Kind, Operation, Risk, Tweak};
use kadr_platform::{AcPowerMode, FileId, PowerScheme};

// References cover the supported interface and intended effect, not undocumented
// backing state. A guide or a detection row never contributes an allowlist target.
const EPIC_FPS: &str = "https://www.epicgames.com/help/c-202300000001636/c-202300000001719/improve-low-fps-in-fortnite-on-pc-a202300000014026";
const SETTINGS: &str =
    "https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-settings";
const WIN_ACCESS: &str = "https://support.microsoft.com/en-us/accessibility/windows/understand-and-explore-windows-settings";
const WIN_WINDOWED: &str = "https://support.microsoft.com/en-us/windows/hardware/display-graphics/optimizations-for-windowed-games-in-windows-11";
const WIN_REFRESH: &str = "https://support.microsoft.com/en-us/windows/change-the-refresh-rate-on-your-monitor-in-windows-c8ea729e-0678-015c-c415-f806f04aae5a";
const WIN_HAGS: &str =
    "https://devblogs.microsoft.com/directx/hardware-accelerated-gpu-scheduling/";
const WIN_TIPS: &str = "https://support.microsoft.com/en-us/windows/experience/performance-optimization/tips-to-improve-pc-performance-in-windows";
const NV_DRS: &str = "https://docs.nvidia.com/nvapi/group__drsapi.html";
const NV_MPO: &str = "https://nvidia.custhelp.com/app/answers/detail/a_id/5157/";
const NV_3D: &str = "https://www.nvidia.com/content/Control-Panel-Help/vLatest/en-us/mergedProjects/3D%20Settings/Manage_3D_Settings_%28reference%29.htm";
const NV_LATENCY: &str =
    "https://www.nvidia.com/en-us/geforce/guides/system-latency-optimization-guide/";
const AMD_GRAPHICS: &str = "https://www.amd.com/en/resources/support-articles/faqs/DH3-012.html";
const AMD_LAG: &str = "https://www.amd.com/en/resources/support-articles/faqs/DH3-033.html";
const AMD_ADRENALIN: &str = "https://www.amd.com/en/products/software/adrenalin.html";
const INTEL_SYNC: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000005552/graphics.html";
const INTEL_ARC: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000095281/graphics.html";
const NV_DOWNLOAD: &str = "https://www.nvidia.com/en-us/drivers/";
const AMD_DOWNLOAD: &str = "https://www.amd.com/en/support/download/drivers.html";
const INTEL_DOWNLOAD: &str = "https://www.intel.com/content/www/us/en/download-center/home.html";
const NV_APP: &str =
    "https://www.nvidia.com/en-us/geforce/news/gfecnt/202411/nvidia-app-download-and-features/";
const AMD_REPLAY: &str = "https://www.amd.com/en/resources/support-articles/faqs/DH3-023.html";
const EPIC_CACHE: &str = "https://www.epicgames.com/help/en-US/c-Category_Fortnite/c-Fortnite_TechnicalSupport/fortnite-stutters-heavily-and-has-below-expected-performance-on-directx-12-a000088950";
const WIN_PLANS: &str =
    "https://learn.microsoft.com/en-us/windows/win32/power/power-policy-settings";
const WIN_SET_PLAN: &str = "https://learn.microsoft.com/en-us/windows/win32/api/powersetting/nf-powersetting-powersetactivescheme";
const WIN_SET_MODE: &str = "https://learn.microsoft.com/en-us/windows/win32/api/powrprof/nf-powrprof-powersetuserconfiguredacpowermode";
const WIN_GET_MODE: &str = "https://learn.microsoft.com/en-us/windows/win32/api/powrprof/nf-powrprof-powergetuserconfiguredacpowermode";
const WIN_MODE: &str = "https://support.microsoft.com/en-us/windows/experience/change-the-power-mode-for-your-windows-pc";
const WIN_CPU: &str = "https://learn.microsoft.com/en-us/windows-hardware/customize/power-settings/options-for-perf-state-engine-maxperformance";
const WIN_POWERCFG: &str = "https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/powercfg-command-line-options";
const WIN_ASPM: &str = "https://learn.microsoft.com/en-us/windows-hardware/customize/power-settings/pci-express-settings-link-state-power-management";
const WIN_USB: &str =
    "https://learn.microsoft.com/en-us/windows-hardware/drivers/usbcon/usb-selective-suspend";
const WIN_STARTUP: &str = "https://support.microsoft.com/en-us/windows/configure-startup-applications-in-windows-115a420a-0bff-4a6f-90e0-1934c844e473";
const DISCORD: &str = "https://support.discord.com/hc/en-us/articles/217659737-Game-Overlay-101";
const WIN_PAGEFILE: &str = "https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/how-to-determine-the-appropriate-page-file-size-for-64-bit-versions-of-windows";
const WIN_TRIM: &str = "https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/fsutil-behavior";
const WIN_STORAGE: &str = "https://support.microsoft.com/en-us/windows/experience/storage-filemanagement/storage-settings-in-windows";
const EPIC_MOVE: &str = "https://www.epicgames.com/help/en-US/c-Category_EpicGamesStore/c-EpicGamesStore_LauncherSupport/how-to-move-an-installed-game-from-the-epic-games-launcher-to-another-directory-on-your-computer-a000084687";
const EPIC_COMPETE: &str = "https://www.fortnite.com/competitive/rules-guidelines/rules-library/new-fortnite-anti-cheat-pc-requirements-and-latest-legal-action";
const AMD_EXPO: &str = "https://www.amd.com/en/products/processors/technologies/expo.html";
const INTEL_XMP: &str =
    "https://www.intel.com/content/www/us/en/gaming/extreme-memory-profile-xmp.html";
const WIN_BCD: &str =
    "https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/bcdedit--deletevalue";
const WIN_MMCSS: &str =
    "https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service";
const WIN_TIMER: &str =
    "https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod";
const WIN_NET: &str = "https://learn.microsoft.com/en-us/windows-server/networking/technologies/network-subsystem/net-sub-performance-tuning-nics";
const EPIC_RENDER: &str = "https://www.epicgames.com/help/en-US/c-Category_Fortnite/c-Fortnite_TechnicalSupport/how-do-i-change-graphic-performance-to-increase-frame-rate-fps-in-fortnite-a000089646";
const EPIC_ARGS: &str = "https://www.epicgames.com/help/c-202300000001636/c-202300000001719/my-rendering-mode-option-in-fortnite-was-not-saved-a202300000017914";
const EPIC_CAP: &str = "https://www.epicgames.com/help/en-US/c-Category_Fortnite/c-Fortnite_TechnicalSupport/how-do-i-adjust-my-fps-in-fortnite-if-it-is-locked-or-capped-a000091881";
const EPIC_GRAPHICS: &str = "https://www.epicgames.com/help/c-34254770/c-38015632/how-do-i-fix-graphic-issues-for-fortnite-a14140539";
const EPIC_INI: &str = "https://www.epicgames.com/help/en-US/c-Category_Fortnite/c-Fortnite_TechnicalSupport/what-do-i-do-if-fortnite-doesn-t-save-my-settings-a000084888";
const INTEL_FPS: &str =
    "https://www.intel.com/content/www/us/en/gaming/resources/how-to-improve-fps-in-fortnite.html";
const INTEL_ETH: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000005593/ethernet-products.html";
const WIN_ADAPTER: &str =
    "https://learn.microsoft.com/en-us/powershell/module/netadapter/get-netadapteradvancedproperty";
const WIN_NET_POWER: &str =
    "https://learn.microsoft.com/en-us/powershell/module/netadapter/get-netadapterpowermanagement";
const INTEL_WIFI_POWER: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000005879/processors.html";
const WIN_RSS: &str =
    "https://learn.microsoft.com/en-us/powershell/module/netadapter/get-netadapterrss";
const INTEL_WIFI: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000005585/wireless.html";
const WIN_DELIVERY: &str = "https://support.microsoft.com/en-us/windows/deployment/updates-lifecycle/delivery-optimization-in-windows";
const WIN_NETSH: &str = "https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/netsh-interface";
const EPIC_PING: &str =
    "https://www.epicgames.com/help/en-US/c-202300000001636/c-202300000001690/a202300000010042";
const INTEL_WIRED: &str =
    "https://www.intel.com/content/www/us/en/gaming/resources/wired-vs-wifi-gaming.html";
const INTEL_THROTTLING: &str =
    "https://www.intel.com/content/www/us/en/support/articles/000088048/processors.html";
const EPIC_MOUSE: &str = "https://www.epicgames.com/help/en-US/c-Category_Fortnite/c-Fortnite_TechnicalSupport/how-do-i-fix-frame-rate-fps-drops-when-moving-my-mouse-in-fortnite-a000089039";

macro_rules! row {
    ($id:literal, $category:literal, $group:literal, $kind:ident, $risk:ident, $effect:ident,
        [$($flag:ident),*], [$($source:ident),+], [$($operation:expr),*]) => {
        Tweak {
            id: $id,
            category: $category,
            subcategory: $group,
            name_key: concat!($id, ".name"),
            summary_key: concat!($id, ".summary"),
            details_key: concat!($id, ".details"),
            sources: &[$($source),+],
            kind: Kind::$kind,
            risk: Risk::$risk,
            effect: Effect::$effect,
            flags: &[$(Flag::$flag),*],
            operations: vec![$($operation),*],
        }
    };
}

pub(super) fn entries() -> Vec<Tweak> {
    vec![
        // Windows.
        row!(
            "win.game_mode",
            "fps",
            "windows",
            Guide,
            Safe,
            Low,
            [],
            [EPIC_FPS, SETTINGS],
            []
        ),
        row!(
            "win.capture_off",
            "fps",
            "windows",
            Guide,
            Safe,
            Low,
            [],
            [SETTINGS, WIN_ACCESS],
            []
        ),
        row!(
            "win.gpu_high_perf",
            "fps",
            "windows",
            Guide,
            Safe,
            High,
            [RestartGame],
            [EPIC_FPS, WIN_WINDOWED],
            []
        ),
        row!(
            "win.refresh_max",
            "fps",
            "windows",
            Guide,
            Safe,
            High,
            [],
            [WIN_REFRESH],
            []
        ),
        row!(
            "win.windowed_optimizations",
            "fps",
            "windows",
            Guide,
            Safe,
            DependsOnPc,
            [RestartGame],
            [WIN_WINDOWED],
            []
        ),
        row!(
            "win.hags",
            "fps",
            "windows",
            Guide,
            TestFirst,
            DependsOnPc,
            [Reboot],
            [EPIC_FPS, WIN_HAGS],
            []
        ),
        row!(
            "win.visual_effects_light",
            "fps",
            "windows",
            Guide,
            Safe,
            Low,
            [],
            [WIN_ACCESS, WIN_TIPS],
            []
        ),
        row!(
            "win.mpo_off",
            "fps",
            "windows",
            Guide,
            TestFirst,
            DependsOnPc,
            [Reboot],
            [NV_MPO],
            []
        ),
        // Drivers.
        row!(
            "nv.power_max",
            "fps",
            "drivers",
            Auto,
            Safe,
            Medium,
            [Nvidia, RestartGame],
            [NV_DRS, NV_3D, NV_LATENCY],
            [Operation::DriverProfileSetting(
                kadr_platform::DriverSetting::Power
            )]
        ),
        row!(
            "nv.vsync_app",
            "fps",
            "drivers",
            Auto,
            Safe,
            Medium,
            [Nvidia, RestartGame, Repair],
            [NV_DRS, NV_3D],
            [Operation::DriverProfileSetting(
                kadr_platform::DriverSetting::Vsync
            )]
        ),
        row!(
            "nv.frame_limit_fix",
            "fps",
            "drivers",
            Auto,
            Safe,
            DependsOnPc,
            [Nvidia, RestartGame, Repair],
            [NV_DRS, NV_3D],
            [Operation::DriverProfileSetting(
                kadr_platform::DriverSetting::FrameLimit
            )]
        ),
        row!(
            "nv.shader_cache_on",
            "fps",
            "drivers",
            Guide,
            Safe,
            DependsOnPc,
            [Nvidia],
            [NV_3D],
            []
        ),
        row!(
            "amd.chill_off",
            "fps",
            "drivers",
            Guide,
            TestFirst,
            DependsOnPc,
            [RestartGame],
            [AMD_GRAPHICS, AMD_LAG],
            []
        ),
        row!(
            "amd.sync_app",
            "fps",
            "drivers",
            Guide,
            TestFirst,
            DependsOnPc,
            [RestartGame],
            [AMD_GRAPHICS],
            []
        ),
        row!(
            "amd.frtc_review",
            "fps",
            "drivers",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [AMD_ADRENALIN, AMD_GRAPHICS],
            []
        ),
        row!(
            "amd.anti_lag",
            "fps",
            "drivers",
            Guide,
            TestFirst,
            DependsOnPc,
            [RestartGame],
            [AMD_LAG, AMD_ADRENALIN],
            []
        ),
        row!(
            "intel.vsync_app",
            "fps",
            "drivers",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [INTEL_SYNC, INTEL_ARC],
            []
        ),
        row!(
            "gpu.driver_update",
            "fps",
            "drivers",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [EPIC_FPS, NV_DOWNLOAD, AMD_DOWNLOAD, INTEL_DOWNLOAD],
            []
        ),
        row!(
            "gpu.instant_replay_off",
            "fps",
            "drivers",
            Guide,
            Safe,
            Low,
            [],
            [NV_APP, AMD_REPLAY],
            []
        ),
        row!(
            "gpu.dx_cache_clear",
            "fps",
            "drivers",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [EPIC_CACHE],
            []
        ),
        // Power.
        row!(
            "power.high_performance",
            "fps",
            "power",
            Auto,
            Safe,
            Medium,
            [],
            [WIN_PLANS, WIN_SET_PLAN, EPIC_FPS],
            [Operation::PowerSchemeActivate(
                PowerScheme::HIGH_PERFORMANCE
            )]
        ),
        row!(
            "power.mode_best",
            "fps",
            "power",
            Auto,
            Safe,
            Medium,
            [],
            [WIN_SET_MODE, WIN_GET_MODE, WIN_MODE],
            [Operation::PowerModeSet(AcPowerMode::Performance)]
        ),
        row!(
            "power.cpu_state_fix",
            "fps",
            "power",
            Guide,
            TestFirst,
            High,
            [],
            [WIN_CPU, WIN_POWERCFG],
            []
        ),
        row!(
            "power.pcie_aspm_off",
            "fps",
            "power",
            Detect,
            TestFirst,
            Low,
            [],
            [WIN_ASPM],
            []
        ),
        row!(
            "power.usb_suspend_off",
            "fps",
            "power",
            Detect,
            TestFirst,
            Low,
            [],
            [WIN_USB],
            []
        ),
        // Background.
        row!(
            "background.startup",
            "fps",
            "background",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_STARTUP],
            []
        ),
        row!(
            "background.overlays",
            "fps",
            "background",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [DISCORD, NV_APP, WIN_TIPS],
            []
        ),
        row!(
            "background.idle_load",
            "fps",
            "background",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_TIPS],
            []
        ),
        // Storage.
        row!(
            "mem.pagefile_restore",
            "fps",
            "storage",
            Guide,
            Safe,
            DependsOnPc,
            [Reboot],
            [WIN_PAGEFILE],
            []
        ),
        row!(
            "disk.trim_on",
            "fps",
            "storage",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_TRIM],
            []
        ),
        row!(
            "disk.free_space",
            "fps",
            "storage",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_STORAGE],
            []
        ),
        row!(
            "disk.move_to_ssd",
            "fps",
            "storage",
            Guide,
            Safe,
            High,
            [],
            [EPIC_MOVE],
            []
        ),
        // Security.
        row!(
            "sec.tournament_status",
            "fps",
            "security",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [EPIC_COMPETE],
            []
        ),
        // Hardware.
        row!(
            "hardware.memory_profile",
            "fps",
            "hardware",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [AMD_EXPO, INTEL_XMP],
            []
        ),
        row!(
            "hardware.memory_layout",
            "fps",
            "hardware",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [WIN_TIPS],
            []
        ),
        row!(
            "hardware.display_connection",
            "fps",
            "hardware",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_WINDOWED, NV_3D],
            []
        ),
        row!(
            "hardware.pcie_link",
            "fps",
            "hardware",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [WIN_ASPM],
            []
        ),
        row!(
            "hardware.laptop_ac",
            "fps",
            "hardware",
            Guide,
            Safe,
            DependsOnPc,
            [Laptop],
            [WIN_MODE],
            []
        ),
        row!(
            "hardware.cpu_slowdown",
            "fps",
            "hardware",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [INTEL_THROTTLING],
            []
        ),
        row!(
            "hardware.mouse_polling",
            "fps",
            "hardware",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [EPIC_MOUSE],
            []
        ),
        // Optimizer residue.
        row!(
            "residue.bcd",
            "fps",
            "optimizer_residue",
            Detect,
            TestFirst,
            DependsOnPc,
            [],
            [WIN_BCD],
            []
        ),
        row!(
            "residue.mmcss",
            "fps",
            "optimizer_residue",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [WIN_MMCSS],
            []
        ),
        row!(
            "residue.process_settings",
            "fps",
            "optimizer_residue",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [WIN_MMCSS, WIN_TIMER],
            []
        ),
        row!(
            "residue.network",
            "fps",
            "optimizer_residue",
            Detect,
            Safe,
            DependsOnPc,
            [],
            [WIN_NET],
            []
        ),
        row!(
            "residue.power_plan",
            "fps",
            "optimizer_residue",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_PLANS, WIN_MODE],
            []
        ),
        // Game.
        row!(
            "fn.rendering_performance",
            "fps",
            "game",
            Guide,
            Safe,
            High,
            [GameSettings, VisualChange, RestartGame],
            [EPIC_RENDER, EPIC_ARGS],
            []
        ),
        row!(
            "fn.fps_cap",
            "fps",
            "game",
            Guide,
            TestFirst,
            Medium,
            [GameSettings],
            [EPIC_CAP],
            []
        ),
        row!(
            "fn.vsync_off",
            "fps",
            "game",
            Guide,
            TestFirst,
            Medium,
            [GameSettings],
            [EPIC_CAP],
            []
        ),
        row!(
            "fn.fullscreen",
            "fps",
            "game",
            Guide,
            TestFirst,
            DependsOnPc,
            [GameSettings],
            [INTEL_FPS, WIN_WINDOWED],
            []
        ),
        row!(
            "fn.low_preset",
            "fps",
            "game",
            Guide,
            Safe,
            High,
            [GameSettings, VisualChange],
            [EPIC_GRAPHICS],
            []
        ),
        row!(
            "fn.render_scale",
            "fps",
            "game",
            Guide,
            TestFirst,
            High,
            [GameSettings, VisualChange],
            [INTEL_FPS],
            []
        ),
        row!(
            "fn.reflex",
            "fps",
            "game",
            Guide,
            Safe,
            Medium,
            [GameSettings, Nvidia],
            [NV_LATENCY],
            []
        ),
        row!(
            "fn.hires_textures_off",
            "fps",
            "game",
            Guide,
            Safe,
            DependsOnPc,
            [GameSettings, VisualChange],
            [EPIC_RENDER],
            []
        ),
        row!(
            "fn.ini_readonly_fix",
            "fps",
            "game",
            Auto,
            Safe,
            DependsOnPc,
            [GameSettings, Repair],
            [EPIC_INI],
            [Operation::FileReadOnly(FileId::FortniteUserSettings, false)]
        ),
        // Adapter.
        row!(
            "net.eee_off",
            "ping",
            "adapter",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [INTEL_ETH, WIN_ADAPTER],
            []
        ),
        row!(
            "net.device_power_off",
            "ping",
            "adapter",
            Detect,
            TestFirst,
            DependsOnPc,
            [],
            [WIN_NET_POWER, INTEL_WIFI_POWER],
            []
        ),
        row!(
            "net.wifi_max_perf",
            "ping",
            "adapter",
            Guide,
            TestFirst,
            DependsOnPc,
            [Wifi, Laptop],
            [INTEL_WIFI_POWER],
            []
        ),
        row!(
            "net.rss_on",
            "ping",
            "adapter",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [WIN_RSS, WIN_NET],
            []
        ),
        row!(
            "net.wifi_roaming_low",
            "ping",
            "adapter",
            Guide,
            TestFirst,
            DependsOnPc,
            [Wifi],
            [INTEL_WIFI],
            []
        ),
        row!(
            "net.interrupt_moderation_off",
            "ping",
            "adapter",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [WIN_NET, INTEL_ETH],
            []
        ),
        // Network windows.
        row!(
            "net.delivery_optimization_off",
            "ping",
            "network_windows",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [WIN_DELIVERY, EPIC_FPS],
            []
        ),
        row!(
            "net.autotuning_restore",
            "ping",
            "network_windows",
            Guide,
            TestFirst,
            DependsOnPc,
            [],
            [WIN_NET, WIN_NETSH],
            []
        ),
        // Router and line.
        row!(
            "net.local_link",
            "ping",
            "router_and_line",
            Guide,
            Safe,
            DependsOnPc,
            [],
            [EPIC_PING, INTEL_WIRED],
            []
        ),
    ]
}
