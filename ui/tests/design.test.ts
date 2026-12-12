import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import en from '../src/locales/en.json';
import ru from '../src/locales/ru.json';
import catalogEn from '../../crates/core/locales/catalog.en.json';
import catalogRu from '../../crates/core/locales/catalog.ru.json';
import rulesEn from '../../crates/core/locales/diagnostics.en.json';
import rulesRu from '../../crates/core/locales/diagnostics.ru.json';
import reportEn from '../../src-tauri/locales/report.en.json';
import reportRu from '../../src-tauri/locales/report.ru.json';

const css = readFileSync('src/theme.css', 'utf8');
const forbidden = /(?:transition:\s*all\b|text-transform:\s*uppercase|(?:linear|radial|conic)-gradient\(|box-shadow:)/;
const colors = /(?:#[\da-f]{3,8}\b|rgba?\()/i;

function luminance(hex: string) {
  const bytes = hex.match(/[\da-f]{2}/gi) ?? [];
  if (bytes.length !== 3) throw new Error(`Expected opaque RGB: ${hex}`);
  const channels = bytes.map(h => parseInt(h, 16) / 255).map(n => n <= .04045 ? n / 12.92 : ((n + .055) / 1.055) ** 2.4);
  return .2126 * channels[0] + .7152 * channels[1] + .0722 * channels[2];
}
function contrast(a: string, b: string) {
  const values = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (values[0] + .05) / (values[1] + .05);
}
const tokens = (block: string) => Object.fromEntries([...block.matchAll(/--([a-z-]+):\s*(#[\da-f]{6});/gi)].map(([, key, value]) => [key, value]));
const dark = tokens(css.match(/:root\s*\{([^}]+)\}/)?.[1] ?? '');
const light = { ...dark, ...tokens(css.match(/:root\[data-theme='light'\]\s*\{([^}]+)\}/)?.[1] ?? '') };

for (const [theme, palette] of Object.entries({ dark, light })) {
  it(`${theme} text and control contrast`, () => {
    for (const surface of ['sidebar', 'page', 'panel', 'control']) {
      for (const ink of ['text', 'secondary', 'muted', 'accent', 'positive', 'caution', 'negative']) {
        expect(contrast(palette[ink], palette[surface]), `${ink} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      }
      expect(contrast(palette.edge, palette[surface]), `control edge on ${surface}`).toBeGreaterThanOrEqual(3);
    }
    expect(contrast(palette.action, palette['action-text'])).toBeGreaterThanOrEqual(4.5);
    expect(contrast(palette.mark, palette.trace)).toBeGreaterThanOrEqual(3);
  });
}

it('keeps copy keyed and locale assets in sync', () => {
  for (const [a, b] of [[en, ru], [catalogEn, catalogRu], [rulesEn, rulesRu], [reportEn, reportRu]]) {
    expect(Object.keys(a).sort()).toEqual(Object.keys(b).sort());
    for (const side of [a, b]) for (const entry of Object.values(side)) {
      for (const s of (typeof entry === 'string' ? [entry] : Object.values(entry))) {
        expect(s.trim()).not.toBe('');
        expect(s).not.toMatch(/[!\p{Extended_Pictographic}]/u);
      }
    }
  }
});

it('keeps semantic colors, palette-free components and a four-pixel spacing rhythm', () => {
  expect(css).not.toMatch(forbidden);
  expect(css.replace(/:root(?:\[.*?\])?\s*\{[^}]+\}/gs, '')).not.toMatch(colors);
  for (const [, prop, value] of css.matchAll(/\b((?:padding|margin)(?:-[a-z-]+)?|(?:row-|column-)?gap)\s*:\s*([^;{}]+)/g)) {
    for (const [, amount] of value.matchAll(/(\d+)px/g)) {
      expect(Number(amount) % 4, `${prop}: ${value}`).toBe(0);
    }
  }
  for (const path of readdirSync('src', { recursive: true }).filter(file => /\.(svelte|ts)$/.test(file))) {
    const source = readFileSync(join('src', path), 'utf8');
    expect(source, path).not.toMatch(/\p{Script=Cyrillic}/u);
    if (path.endsWith('.svelte')) {
      expect(source, path).not.toMatch(colors);
      expect(source.replace(/<script[\s\S]*?<\/script>/g, ''), path).not.toMatch(/>\s*[A-Za-z][\w .!?'-]*\s*</);
    }
  }
});
