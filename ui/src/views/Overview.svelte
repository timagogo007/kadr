<script lang="ts">
  import { ArrowRight, Download, ScanLine } from 'lucide-svelte';
  import type { Copy } from '../copy';
  import { known, severities, steps, type Analysis, type Diff, type Step } from '../model';
  let { copy: c, analysis, diff, scanning, step, ready, canFix, check, exportReport, openTweak, fix }:
    { copy: Copy; analysis?: Analysis; diff?: Diff; scanning: boolean; step?: Step; ready: boolean; canFix: boolean;
      check: () => void; exportReport: () => void; openTweak: (id: string) => void; fix: () => void } = $props();
  const findings = $derived(analysis?.checks.filter(c => c.outcome.status === 'finding') ?? []);
  const healthy = $derived(analysis?.checks.filter(c => c.outcome.status === 'healthy') ?? []);
  const unknown = $derived(analysis?.checks.filter(c => c.outcome.status === 'unknown') ?? []);
  const readout = $derived.by(() => {
    const snapshot = analysis?.snapshot;
    const system = known(snapshot?.system);
    const display = known(snapshot?.displays)?.find(d => d.primary)?.current_millihertz;
    const names = known(snapshot?.gpus)?.flatMap(g => g.model ? [g.model] : []);
    return [
      ['build', system?.windows_build?.toString()],
      ['cpu', system?.logical_processors == null ? undefined : c.num(system.logical_processors)],
      ['ram', system?.installed_ram_bytes == null ? undefined : c.unit(system.installed_ram_bytes, 'bytes')],
      ['display', display == null ? undefined : c.unit(display, 'millihertz')],
      ['gpu', names?.length ? names.join(' · ') : undefined],
    ];
  });
</script>

{#if !analysis && !scanning}
  <section class="bench" aria-labelledby="start-title">
    <div class="bench-main">
      <h2 id="start-title">{c.t('startTitle')}</h2>
      <p>{c.t('startBody')}</p>
      <button class="primary" type="button" disabled={!ready} onclick={check}><ScanLine aria-hidden="true" size={16} strokeWidth={1.5} />{c.t('checkPc')}</button>
    </div>
    <aside class="bench-rail">
      <h3>{c.t('startRail')}</h3>
      <ul>{#each ['startRailWindows', 'startRailGame', 'startRailEvents'] as key}
        <li><span class="square" aria-hidden="true"></span>{c.t(key)}</li>
      {/each}</ul>
    </aside>
  </section>
{:else if scanning}
  <section class="panel progress-panel" aria-labelledby="scan-title" aria-busy="true">
    <h2 id="scan-title">{c.t('scanning')}</h2>
    <progress max={steps.length} value={step ? steps.indexOf(step) + 1 : 0} aria-labelledby="scan-title"></progress>
    <ol class="stages">{#each steps as item}
      <li aria-current={item === step ? 'step' : undefined}>{c.t(`step.${item}`)}</li>
    {/each}</ol>
    <span class="sr-only" role="status">{step ? c.t(`step.${step}`) : c.t('scanning')}</span>
  </section>
{:else if analysis}
  <section aria-labelledby="facts-title" class="analysis-header">
    <div class="section-head">
      <div><h2 id="facts-title">{c.t('systemFacts')}</h2><p class="meta">{c.t('lastCheck', { date: c.date(analysis.snapshot.captured_at_unix_ms) })}</p></div>
      <div class="actions">
        <button type="button" onclick={exportReport}><Download aria-hidden="true" size={16} strokeWidth={1.5} />{c.t('exportReport')}</button>
        <button type="button" class="primary" onclick={check}>{c.t('checkAgain')}</button>
      </div>
    </div>
    <dl class="instruments">{#each readout as [label, value]}
      <div><dt>{c.t(label ?? '')}</dt><dd>{value ?? c.t('unavailable')}</dd></div>
    {/each}</dl>
    <p class="meta">{c.t('scanSummary', { checked: findings.length + healthy.length, unknown: unknown.length, skipped: analysis.checks.length - findings.length - healthy.length - unknown.length })}</p>
  </section>
  {#if diff && Object.values(diff).some(list => list.length)}
    <section class="panel" aria-labelledby="diff-heading">
      <h2 id="diff-heading">{c.t('comparison')}</h2>
      <dl class="diff">{#each (['resolved', 'appeared', 'regressed'] as const) as key}
        {#if diff[key].length}<div><dt>{c.t(key)}</dt><dd>{diff[key].map(id => c.rule(id).title).join(' · ')}</dd></div>{/if}
      {/each}</dl>
    </section>
  {/if}
  {#if canFix}<div class="actions"><button type="button" class="primary" onclick={fix}>{c.t('fixSafe')}<ArrowRight aria-hidden="true" size={16} strokeWidth={1.5} /></button></div>{/if}
  {#if !findings.length}<p class="panel">{c.t('emptyFindings')}</p>{/if}
  {#each severities as severity}
    {@const entries = findings.filter(c => c.severity === severity)}
    {#if entries.length}
      <section class="finding-group" aria-labelledby={`heading-${severity}`}>
        <h2 id={`heading-${severity}`} class="signal" data-tone={severity}><span class="dot"></span>{c.t('countTitle', { title: c.t(severity), count: entries.length })}</h2>
        <ul class="ledger">
          {#each entries as check (check.id)}
            {@const content = c.rule(check.id)}
            {@const remedy = check.remedy}
            {@const facts = check.outcome.status === 'finding' ? check.outcome.facts.map(c.fact).filter(Boolean) : []}
            <li class="finding">
              <div><h3>{content.title}</h3>{#if facts.length}<p class="datum">{facts.join(' · ')}</p>{/if}<p>{content.detail}</p></div>
              {#if remedy.kind === 'guide' || remedy.kind === 'none'}
                {#if content.action}<p>{content.action}</p>{/if}
              {/if}
              {#if remedy.kind === 'tweak'}<button type="button" onclick={() => openTweak(remedy.id)}>{c.t('showTweak')}<ArrowRight aria-hidden="true" size={16} strokeWidth={1.5} /></button>{/if}
            </li>
          {/each}
        </ul>
      </section>
    {/if}
  {/each}
  {#each [ ['healthyCount', healthy], ['unknownCount', unknown] ] as [key, checks]}
    {#if typeof key === 'string' && Array.isArray(checks) && checks.length}
      <details class="panel compact"><summary>{c.t(key, { count: checks.length })}</summary>
        <ul class="plain-list">{#each checks as item (item.id)}<li>{c.rule(item.id).title}</li>{/each}</ul>
      </details>
    {/if}
  {/each}
{/if}
