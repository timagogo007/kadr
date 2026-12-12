export type Subregion = 'oregon' | 'northern_california' | 'iowa' | 'texas' | 'mexico' | 'ohio' | 'virginia'
  | 'united_kingdom' | 'france' | 'germany' | 'sao_paulo' | 'tokyo' | 'sydney' | 'bahrain' | 'mumbai' | 'israel';
export type Readings = {
  sent: number; received: number; average_ms: number; min_ms: number; max_ms: number; jitter_ms: number | null; loss_percent: number;
};
export type Sample = { status: 'measured'; readings: Readings } | { status: 'no_replies'; sent: number }
  | { status: 'dns_unavailable' } | { status: 'unavailable' };
export type Reading = { id: Subregion; sample: Sample };
export type RegionalReport = { results: Reading[]; best: Subregion | null };
export type LocalLink = {
  medium: 'ethernet' | 'wifi' | 'other' | null;
  receive_mbps: number | null; transmit_mbps: number | null;
  wifi_band: 'ghz2_4' | 'ghz5' | 'ghz6' | 'other' | null;
  wifi_channel: number | null; wifi_signal_percent: number | null; traffic_bytes_per_second: number | null;
};
export type LocalReport = { link: LocalLink | null; gateway: Sample; gateway_warning: boolean; traffic_warning: boolean };

export const average = (sample: Sample) => sample.status === 'measured' ? sample.readings.average_ms : Infinity;
export const ladder = (rows: Reading[]) => [...rows].sort((a, b) => average(a.sample) - average(b.sample) || a.id.localeCompare(b.id, 'en'));
export const axis = (rows: Reading[]) => Math.max(50, Math.ceil(Math.max(0, ...rows.flatMap(row => row.sample.status === 'measured' ? [row.sample.readings.average_ms] : [])) / 50) * 50);
