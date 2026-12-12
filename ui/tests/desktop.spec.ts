import { expect, test, type Page } from '@playwright/test';
import { mkdir } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { defaultSettings, type Settings, type Analysis, type Tweak, type Change, type Plan } from '../src/model';

const id = 'power.high_performance';
const game = 'fn.ini_readonly_fix';
const analysis: Analysis = {
  snapshot: {
    captured_at_unix_ms: Date.UTC(2026, 7, 19, 12),
    system: { status: 'known', data: { windows_build: 26100, logical_processors: 16, installed_ram_bytes: 16 * 2 ** 30 } },
    displays: { status: 'known', data: [{ primary: true, current_millihertz: 60000 }] },
    gpus: { status: 'known', data: [{ model: 'AMD Radeon RX 7600' }] },
    tweaks: { [id]: { state: 'not_applied' }, [game]: { state: 'unavailable', reason: 'game_running' } },
  },
  checks: [
    { id: 'win.refresh', group: 'windows', severity: 'problem', remedy: { kind: 'tweak', id: 'win.refresh_max' }, outcome: { status: 'finding', facts: [{ kind: 'comparison', actual: 60000, reference: 240000, unit: 'millihertz' }] } },
    { id: 'power.plan', group: 'power', severity: 'worth_fixing', remedy: { kind: 'tweak', id }, outcome: { status: 'finding', facts: [{ kind: 'flag' }] } },
    { id: 'win.game_mode', group: 'windows', severity: 'worth_fixing', remedy: { kind: 'none' }, outcome: { status: 'healthy', facts: [] } },
    { id: 'tournament.iommu', group: 'tournament', severity: 'good_to_know', remedy: { kind: 'none' }, outcome: { status: 'unknown' } },
  ],
};
const source = 'https://learn.microsoft.com/en-us/windows/win32/power/power-policy-settings';
const catalog: Tweak[] = [
  { id: 'win.refresh_max', category: 'fps', subcategory: 'windows', kind: 'guide', risk: 'safe', effect: 'high', flags: [], sources: [source] },
  { id: 'win.windowed_optimizations', category: 'fps', subcategory: 'windows', kind: 'guide', risk: 'safe', effect: 'depends_on_pc', flags: [], sources: [source] },
  { id, can_write: true, category: 'fps', subcategory: 'power', kind: 'auto', risk: 'safe', effect: 'medium', flags: [], sources: [source] },
  { id: game, category: 'fps', subcategory: 'game', kind: 'auto', risk: 'safe', effect: 'depends_on_pc', flags: ['repair', 'game_settings'], sources: [source] },
  { id: 'net.interrupt_moderation_off', category: 'ping', subcategory: 'adapter', kind: 'guide', risk: 'test_first', effect: 'depends_on_pc', flags: [], sources: [source] },
];
const change: Change = { target: 'active_power_scheme', before: { kind: 'label', id: 'balanced' }, after: { kind: 'label', id: 'high_performance' } };

async function fixture(page: Page, settings = defaultSettings) {
  await page.addInitScript(({ settings, catalog, analysis, change, id }) => {
    const browser = window as unknown as { __TAURI_INTERNALS__: unknown; __KADR_INITIAL__: Settings };
    const saved = () => JSON.parse(localStorage.getItem('mock-settings') ?? JSON.stringify(settings)) as Settings;
    browser.__KADR_INITIAL__ = saved();
    document.addEventListener('DOMContentLoaded', () => document.documentElement.dataset.theme = saved().theme);
    const callbacks = new Map<number, (payload: unknown) => void>();
    let sequence = 0;
    let applied = false;
    let plan: Plan | undefined;
    let rows: (typeof change & { action?: string })[] = [];
    const current = () => {
      const report = structuredClone(analysis);
      report.snapshot.tweaks![id].state = applied ? 'applied' : 'not_applied';
      if (applied) Object.assign(report.checks[1].outcome, { status: 'healthy', facts: [] });
      return report;
    };
    const progress = (channel: { id: number }, message: string) => {
      callbacks.get(channel.id)?.({ index: 0, message });
      callbacks.get(channel.id)?.({ index: 1, end: true });
    };
    browser.__TAURI_INTERNALS__ = {
      transformCallback(callback: (data: unknown) => void) { callbacks.set(++sequence, callback); return sequence; },
      unregisterCallback(key: number) { callbacks.delete(key); },
      async invoke(command: string, args: Record<string, unknown> = {}) {
        switch (command) {
          case 'bootstrap': return { version: '0.1.0', settings: saved(), can_write: true, catalog };
          case 'save_settings': localStorage.setItem('mock-settings', JSON.stringify(args.settings)); return saved();
          case 'analyze_pc':
            progress(args.onProgress as { id: number }, 'graphics');
            return { analysis: current() };
          case 'preview_apply':
            if (!(args.ids as string[]).includes(id)) throw new Error('Unexpected selection');
            return plan = { token: 'apply-fixture', action: 'apply', rows: [{ id, changes: [change] }] };
          case 'preview_revert': return plan = { token: 'revert-fixture', action: 'revert', rows: [{ id, changes: [{ ...change, before: change.after, after: change.before }] }] };
          case 'execute_plan':
            if (!plan || args.token !== plan.token || JSON.stringify(args.ids) !== JSON.stringify([id])) throw new Error('Unexpected plan');
            applied = plan.action === 'apply';
            rows = [{ ...plan.rows[0].changes[0], action: plan.action }, ...rows];
            progress(args.onProgress as { id: number }, id);
            return { batch: { results: [{ id, status: applied ? 'applied' : 'reverted' }], reboot: false }, analysis: current() };
          case 'get_history': return { baseline: true, incomplete: false, rows: rows.map((entry, i) => ({ id, changes: [entry], when: analysis.snapshot.captured_at_unix_ms, sequence: rows.length - i, action: entry.action, active: applied && i === 0 })) };
          case 'export_report': return true;
          default: throw new Error(`Unexpected IPC ${command}`);
        }
      },
    };
  }, { settings, catalog, analysis, change, id });
  await page.goto('/');
}

async function noClipping(page: Page) {
  const overflow = await page.evaluate(() => {
    const scrolls = [document.documentElement, ...document.querySelectorAll('main, .tweak-row, button, select')];
    return scrolls.filter(el => el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 2)
      .map(el => el.textContent?.trim().slice(0, 120));
  });
  expect(overflow).toEqual([]);
}

for (const language of ['en', 'ru'] as const) for (const theme of ['dark', 'light'] as const) {
  const copy = createRequire(import.meta.url)(`../src/locales/${language}.json`) as Record<string, string>;
  const t = (key: string, substitutions: Record<string, string | number> = {}) => copy[key].replace(/{(\w+)}/g, (token, name) => String(substitutions[name] ?? token));
  test(`${language} ${theme}: screens and verified apply/revert flow`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', e => errors.push(e.message));
    await fixture(page, { ...defaultSettings, language, theme });
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await expect(page.locator('html')).toHaveAttribute('lang', language);
    const capture = async (screen: string) => {
      await noClipping(page);
      if (process.env.KADR_CAPTURE === '1') {
        await mkdir('../design/screenshots', { recursive: true });
        await page.evaluate(() => document.fonts.ready);
        await page.screenshot({ path: `../design/screenshots/${language}-${theme}-${screen}.png` });
      }
    };
    await page.getByRole('button', { name: t('checkPc'), exact: true }).click();
    await expect(page.getByRole('heading', { name: t('systemFacts') })).toBeVisible();
    await expect(page.locator('.instruments')).toContainText(language === 'en' ? '60 Hz' : '60 Гц');
    await capture('overview');
    await page.getByRole('button', { name: t('fps'), exact: true }).click();
    await capture('fps');
    await page.setViewportSize({ width: 900, height: 560 });
    await noClipping(page);
    await page.setViewportSize({ width: 1240, height: 820 });
    await page.getByRole('button', { name: t('selectSafe') }).click();
    await page.getByRole('button', { name: t('applySelected', { count: 1 }) }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await dialog.getByRole('checkbox').uncheck();
    await expect(dialog.getByRole('button', { name: t('apply'), exact: true })).toBeDisabled();
    await dialog.getByRole('checkbox').check();
    await capture('review');
    await dialog.getByRole('button', { name: t('apply'), exact: true }).click();
    await expect(page.getByRole('heading', { name: t('result') })).toBeFocused();
    await page.getByRole('button', { name: t('history'), exact: true }).click();
    await page.getByRole('button', { name: t('close'), exact: true }).click();
    await expect(page.getByText(t('baselineReady'))).toBeVisible();
    await capture('history');
    await page.getByRole('button', { name: t('revert'), exact: true }).click();
    await dialog.getByRole('button', { name: t('confirmRevert'), exact: true }).click();
    await expect(page.getByRole('heading', { name: t('result') })).toBeVisible();
    for (const screen of ['ping', 'benchmark', 'settings', 'about']) {
      await page.getByRole('button', { name: t(screen), exact: true }).click();
      await expect(page.getByRole('heading', { name: t(screen), exact: true })).toBeFocused();
      await capture(screen);
    }
    expect(errors).toEqual([]);
  });
}

test('first run defaults; language and theme switch in place and persist', async ({ page }) => {
  await fixture(page);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expect(page.locator('html')).toHaveAttribute('lang', 'en');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('link', { name: 'Skip to content' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.locator('main')).toBeFocused();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await page.evaluate(() => { document.body.dataset.sameDocument = 'yes'; });
  await page.getByLabel('Language').selectOption('ru');
  await page.getByLabel('Тема').selectOption('light');
  await expect(page.getByRole('heading', { name: 'Настройки', exact: true })).toBeVisible();
  await expect(page.locator('body')).toHaveAttribute('data-same-document', 'yes');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Обзор', exact: true })).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
});
