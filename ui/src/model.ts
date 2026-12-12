export type Language = 'en' | 'ru';
export type Theme = 'dark' | 'light';
export type Screen = 'overview' | 'fps' | 'ping' | 'benchmark' | 'history' | 'settings' | 'about';
export type Settings = { schema: 1; language: Language; theme: Theme; restore_point: boolean };
export const defaultSettings: Settings = { schema: 1, language: 'en', theme: 'dark', restore_point: true };

export function decodeSettings(input: unknown): Settings {
  if (!input || typeof input !== 'object') return { ...defaultSettings };
  const item = input as Partial<Settings>;
  if (item.schema !== 1 || !['en', 'ru'].includes(item.language ?? '') ||
      !['dark', 'light'].includes(item.theme ?? '') || typeof item.restore_point !== 'boolean') {
    return { ...defaultSettings };
  }
  return { ...item } as Settings;
}

export const steps = ['system', 'graphics', 'memory_and_storage', 'background', 'game_and_network', 'events_and_security', 'catalog'] as const;
export type Step = typeof steps[number];
export const severities = ['problem', 'worth_fixing', 'good_to_know'] as const;
export type Severity = typeof severities[number];
export type Missing = 'not_collected' | 'unavailable' | 'access_denied' | 'invalid_data' | 'read_failed' | 'game_running';
export type Readout<T> = { status: 'known'; data: T } | { status: 'missing'; data: Missing };
export const known = <T>(readout?: Readout<T>) => readout?.status === 'known' ? readout.data : undefined;
export type Unit = 'millihertz' | 'millifps' | 'bytes' | 'percent' | 'days' | 'count' | 'lanes' | 'mt_per_second' | 'megabits_per_second' | 'bytes_per_second';
type Resolution = { width: number; height: number };
export type Fact =
  | { kind: 'flag' }
  | { kind: 'value'; value: number; unit: Unit }
  | { kind: 'comparison'; actual: number; reference: number; unit: Unit }
  | { kind: 'resolutions'; current: Resolution; native: Resolution }
  | { kind: 'space'; index: number; free_bytes: number; total_bytes: number }
  | { kind: 'event_count'; count: number; last_unix_ms: number; days: number }
  | { kind: 'gateway'; sent: number; received: number; jitter_ms: number | null }
  | { kind: 'tpm'; state: 'ready2' | 'not_ready2' | 'present2' | 'earlier' | 'absent' };
export type Check = {
  id: string; group: string; severity: Severity;
  remedy: { kind: 'guide' | 'tweak'; id: string } | { kind: 'none' };
  outcome: { status: 'finding' | 'healthy'; facts: Fact[] } | { status: 'unknown' | 'not_applicable' };
};
export type TweakState = 'applied' | 'not_applied' | 'partial' | 'drifted' | 'manual' | 'unavailable';
export type TweakStatus = { state: TweakState; reason?: Missing };
export type Snapshot = {
  captured_at_unix_ms: number;
  system?: Readout<{ windows_build: number | null; logical_processors: number | null; physical_cores?: number | null; installed_ram_bytes?: number | null }>;
  gpus?: Readout<{ model: string | null }[]>;
  displays?: Readout<{ current_millihertz: number | null; primary: boolean }[]>;
  tweaks?: Record<string, TweakStatus>;
};
export type Analysis = { snapshot: Snapshot; checks: Check[] };
export type Diff = { resolved: string[]; appeared: string[]; regressed: string[] };
export type Tweak = {
  id: string; category: 'fps' | 'ping'; subcategory: string; kind: 'auto' | 'guide' | 'detect';
  risk: 'safe' | 'test_first' | 'risky'; effect: 'high' | 'medium' | 'low' | 'depends_on_pc';
  flags: string[]; sources: string[]; can_write?: boolean;
};
export type Selection = { game_settings: boolean; visual_changes: boolean };
export type Change = { target: string; before: Value; after: Value };
export type Value = { kind: 'label'; id: string } | { kind: 'literal'; value: string }
  | { kind: 'driver'; id: string; origin: string; number: number };
export type PlanRow = { id: string; changes: Change[]; drifted?: boolean; reboot?: boolean };
export type Plan = { token: string; action: 'apply' | 'revert'; rows: PlanRow[] };
export type ResultRow = { id: string; status: 'applied' | 'reverted' | 'skipped' | 'failed'; reason?: string };
export type Batch = { results: ResultRow[]; reboot: boolean; restore?: 'created' | 'unavailable' };
export type History = { rows: (PlanRow & { sequence: number; when: number; action: 'apply' | 'revert'; active: boolean })[]; baseline: boolean; incomplete: boolean };
export type Bootstrap = { version: string; catalog: Tweak[]; settings: Settings; can_write: boolean };

export function canSelect(status?: TweakStatus): boolean {
  return status?.state === 'not_applied' || status?.state === 'partial';
}

// Presentation hint only. The native preview must independently enforce the
// catalog, live status, flags and trusted findings; this is not a write grant.
export function safeIds(catalog: Tweak[], analysis: Analysis | undefined, options: Selection): string[] {
  const repairs = new Set(analysis?.checks.flatMap(c => c.outcome.status === 'finding' && c.remedy.kind === 'tweak' ? [c.remedy.id] : []));
  const ids = catalog.filter(t => t.kind === 'auto' && t.can_write === true && t.risk === 'safe' && t.id !== 'win.mpo_off' &&
    !t.flags.includes('nvidia') && canSelect(analysis?.snapshot.tweaks?.[t.id]) &&
    (!t.flags.includes('repair') || repairs.has(t.id)) &&
    (!t.flags.includes('game_settings') || options.game_settings) &&
    (!t.flags.includes('visual_change') || options.visual_changes)).map(t => t.id);
  // Mutually exclusive. Prefer the mode that retains the Balanced plan.
  return ids.includes('power.mode_best') ? ids.filter(id => id !== 'power.high_performance') : ids;
}
