import en from './locales/en.json';
import ru from './locales/ru.json';
import catalogEn from '../../crates/core/locales/catalog.en.json';
import catalogRu from '../../crates/core/locales/catalog.ru.json';
import rulesEn from '../../crates/core/locales/diagnostics.en.json';
import rulesRu from '../../crates/core/locales/diagnostics.ru.json';
import type { Fact, Language, Unit, Value } from './model';

type Args = Record<string, string | number>;
export function copyFor(language: Language) {
  const bank: Record<string, string> = language === 'ru' ? ru : en;
  const catalog: Record<string, string> = language === 'ru' ? catalogRu : catalogEn;
  const rules: Record<string, { title: string; detail: string; action?: string }> = language === 'ru' ? rulesRu : rulesEn;
  const locale = language === 'ru' ? 'ru-RU' : 'en-US';
  const fmt = new Intl.NumberFormat(locale, { maximumFractionDigits: 2 });
  const clock = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short' });
  const num = (n: number) => fmt.format(n);
  const date = (n: number) => clock.format(n);
  const t = (key: string, args: Args = {}) => (bank[key] ?? key).replace(/\{(\w+)\}/g, (token, name: string) => {
    const value = args[name];
    return typeof value === 'number' ? num(value) : value ?? token;
  });
  const tweak = (id: string, field: 'name' | 'summary' | 'details' = 'name') => catalog[`${id}.${field}`] ?? id;
  const rule = (id: string) => rules[id] ?? { title: id, detail: '' };
  function unit(number: number, unit: Unit) {
    switch (unit) {
      case 'count': return num(number);
      case 'millihertz': return t('unit.hz', { number: number / 1000 });
      case 'millifps': return t('unit.fps', { number: number / 1000 });
      case 'bytes': return t('unit.gib', { number: number / 2 ** 30 });
      case 'days': return t('unit.days', { number: new Intl.NumberFormat(locale, { style: 'unit', unit: 'day', unitDisplay: 'short' }).format(number) });
      default: return t(`unit.${unit}`, { number });
    }
  }
  function fact(fact: Fact): string {
    const compare = (actual: string, reference: string) => t('fact.compare', { actual, reference });
    switch (fact.kind) {
      case 'flag': return '';
      case 'value': return unit(fact.value, fact.unit);
      case 'comparison': return compare(unit(fact.actual, fact.unit), unit(fact.reference, fact.unit));
      case 'resolutions': return compare(`${fact.current.width} × ${fact.current.height}`, `${fact.native.width} × ${fact.native.height}`);
      case 'space': return t('fact.space', { index: fact.index + 1, free: unit(fact.free_bytes, 'bytes'), total: unit(fact.total_bytes, 'bytes') });
      case 'event_count': return t('fact.events', { count: fact.count, days: unit(fact.days, 'days'), date: date(fact.last_unix_ms) });
      case 'gateway': return [t('fact.gateway', { sent: fact.sent, received: fact.received }), fact.jitter_ms === null ? '' : t('fact.jitter', { value: t('unit.ms', { number: fact.jitter_ms }) })].filter(Boolean).join(' · ');
      case 'tpm': return t(`tpm.${fact.state}`);
    }
  }
  const value = (v: Value) => {
    if (v.kind === 'literal') return v.value;
    if (v.kind === 'label') return t(`value.${v.id}`);
    return t('driverValue', { value: t(`value.${v.id}`, { number: v.number }), origin: t(`origin.${v.origin}`) });
  };
  return { t, tweak, rule, num, date, unit, fact, value };
}
export type Copy = ReturnType<typeof copyFor>;
