import { describe, expect, it } from 'vitest';
import { copyFor } from '../src/copy';
import { decodeSettings, defaultSettings, safeIds, type Analysis, type Tweak } from '../src/model';

const row: Tweak = { id: 'power.high_performance', category: 'fps', can_write: true, subcategory: 'power', kind: 'auto', risk: 'safe', effect: 'medium', flags: [], sources: [] };
const repair: Tweak = { ...row, id: 'fn.ini_readonly_fix', flags: ['repair', 'game_settings', 'visual_change'] };
const scan: Analysis = {
  snapshot: { captured_at_unix_ms: 0, tweaks: { [row.id]: { state: 'not_applied' }, [repair.id]: { state: 'partial' } } },
  checks: [{ id: 'game.ini_readonly', group: 'game', severity: 'worth_fixing', remedy: { kind: 'tweak', id: repair.id }, outcome: { status: 'finding', facts: [] } }],
};

describe('desktop presentation', () => {
  it('defaults missing and unknown settings consistently', () => {
    expect(decodeSettings(undefined)).toEqual(defaultSettings);
    expect(decodeSettings({ ...defaultSettings, language: 'es', theme: 'light' })).toEqual(defaultSettings);
    expect(decodeSettings({ ...defaultSettings, language: 'ru', theme: 'light' }).language).toBe('ru');
  });
  it('requires trusted finding, applicable state and both opt-ins', () => {
    const catalog = [row, repair, { ...row, id: 'win.mpo_off' }, { ...row, id: 'risky', risk: 'risky' }];
    const none = { game_settings: false, visual_changes: false };
    expect(safeIds(catalog, undefined, none)).toEqual([]);
    expect(safeIds(catalog, scan, none)).toEqual([row.id]);
    expect(safeIds(catalog, scan, { ...none, game_settings: true })).toEqual([row.id]);
    expect(safeIds(catalog, scan, { game_settings: true, visual_changes: true })).toEqual([row.id, repair.id]);
    expect(safeIds(catalog, { ...scan, checks: [] }, { game_settings: true, visual_changes: true })).toEqual([row.id]);
  });
  it('reformats saved facts and deltas from the same locale-independent data', () => {
    const en = copyFor('en'), ru = copyFor('ru');
    const readout = { kind: 'comparison', actual: 59940, reference: 240000, unit: 'millihertz' } as const;
    expect(en.fact(readout)).toBe('59.94 Hz now · 240 Hz reference');
    expect(ru.fact(readout)).toBe('Сейчас: 59,94 Гц · ориентир: 240 Гц');
    expect(en.rule('win.refresh').title).not.toBe(ru.rule('win.refresh').title);
    expect(ru.value({ kind: 'label', id: 'balanced' })).toBe('Сбалансированная');
    expect(ru.value({ kind: 'literal', value: '381b4222-f694-41f0-9685-ff5bb260df2e' })).toBe('381b4222-f694-41f0-9685-ff5bb260df2e');
  });
});
