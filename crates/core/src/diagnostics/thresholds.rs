// Product heuristics (spec §7 unless noted), not hardware limits or measured gains.
pub const EVENT_DAYS: u8 = 30;
pub const IDLE_SECONDS: u8 = 5;
pub(super) const DAY_SECONDS: u64 = 86_400;
pub(super) const DAY_MS: u64 = DAY_SECONDS * 1_000;
pub(super) const UPTIME_SECONDS: u64 = 7 * DAY_SECONDS;
pub(super) const DRIVER_AGE_MS: u64 = 183 * DAY_MS; // Approximately six months.
pub(super) const CPU_MAX_PERCENT: u8 = 100;
pub(super) const IDLE_CPU_PERCENT: u8 = 10;
pub(super) const IDLE_MEMORY_PERCENT: u8 = 70;
pub(super) const GIB: u64 = 1 << 30;
pub(super) const RAM_BYTES: u64 = 16 * GIB;
// Typical base speeds in §5.7, not proof that XMP/EXPO is disabled.
pub(super) const DDR4_BASE: std::ops::RangeInclusive<u32> = 2133..=2666;
pub(super) const DDR5_BASE: u32 = 4800;
pub(super) const FREE_SPACE_PERCENT: u128 = 10;
pub(super) const FREE_SPACE_BYTES: u64 = 20 * GIB; // Use binary units and display GiB.
pub(super) const STARTUP_COUNT: u32 = 10; // Editorial threshold for a review.
pub(super) const ETHERNET_SLOW_MBPS: u64 = 100;
pub(super) const ETHERNET_GIGABIT_MBPS: u64 = 1000;
pub(super) const WIFI_SIGNAL_PERCENT: u8 = 50; // Signal quality is not an RF diagnosis.
pub(crate) const GATEWAY_JITTER_MS: u32 = 5; // Pilot local-link heuristic, not an SLA.
pub(crate) const BACKGROUND_BYTES_PER_SECOND: u64 = 1_000_000; // ~8 Mbps, pilot threshold.
pub(super) const VRAM_BYTES_WARN: u64 = 4 * GIB; // Review DX12 quality only; not a requirement.
// Accept fractional rates and the common VRR cap ~3 FPS below refresh (§5.9).
pub(crate) const FPS_CAP_TOLERANCE_MILLI: u32 = 3_100;
pub(super) const REFRESH_TOLERANCE_MILLI: u32 = 500; // Ignore 59.94 vs 60 Hz representations.
