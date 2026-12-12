<script lang="ts">
  import { ChevronRight, ExternalLink } from 'lucide-svelte';
  import type { Copy } from '../copy';
  import { canSelect, type Analysis, type Selection, type Tweak } from '../model';
  let { copy: c, category, items, analysis, canWrite, selected, options, expanded, busy, toggle, expand, setOption, chooseSafe, review, revert, openSource }:
    { copy: Copy; category: 'fps' | 'ping'; items: Tweak[]; analysis?: Analysis; canWrite: boolean; selected: string[];
      options: Selection; expanded?: string; busy: boolean; toggle: (id: string) => void; expand: (id: string) => void;
      setOption: (key: keyof Selection, value: boolean) => void; chooseSafe: () => void; review: (id?: string) => void;
      revert: (id: string) => void; openSource: (id: string, index: number) => void } = $props();
  const groups = $derived([...new Set(items.map(t => t.subcategory))]);
  const findingIds = $derived(new Set(analysis?.checks.flatMap(check => check.outcome.status === 'finding' && check.remedy.kind === 'tweak' ? [check.remedy.id] : [])));
</script>

{#if category === 'ping'}
  <section class="panel empty"><h2>{c.t('pingEmpty')}</h2><p>{c.t('pingEmptyBody')}</p></section>
{/if}
{#if items.length}
  <section class="catalog-toolbar" aria-label={c.t('tweak')}>
    <div class="actions">
      <button type="button" disabled={!canWrite || !analysis || busy} onclick={chooseSafe}>{c.t('selectSafe')}</button>
      <button class="primary" type="button" disabled={!canWrite || !selected.length || busy} onclick={() => review()}>{c.t('applySelected', { count: selected.length })}</button>
    </div>
    {#if canWrite}
      <div class="options">
        <label><input type="checkbox" checked={options.game_settings} onchange={e => setOption('game_settings', e.currentTarget.checked)} />{c.t('optionGame')}</label>
        <label><input type="checkbox" checked={options.visual_changes} onchange={e => setOption('visual_changes', e.currentTarget.checked)} />{c.t('optionVisual')}</label>
      </div>
      {#if !analysis}<p class="meta">{c.t('needsCheck')}</p>{/if}
    {:else}<p class="meta">{c.t('readOnly')}</p>{/if}
  </section>
  <nav class="index" aria-label={c.t('jump')}>
    {#each groups as group (group)}<a href={`#group-${group}`}>{c.t(`section.${group}`)}</a>{/each}
  </nav>
  {#each groups as group (group)}
    {@const rows = items.filter(t => t.subcategory === group)}
    {@const findings = rows.filter(t => findingIds.has(t.id)).length}
    <section class="catalog-section" id={`group-${group}`} aria-labelledby={`title-${group}`}>
      <div class="section-head"><h2 id={`title-${group}`}>{c.t(`section.${group}`)}</h2>
        {#if findings}<span class="meta">{c.t('findingsCount', { count: findings })}</span>{/if}
      </div>
      <div class="tweak-table">
        <div class="tweak-row table-labels" aria-hidden="true"><span></span><span>{c.t('tweak')}</span><span>{c.t('summaryLabel')}</span><span>{c.t('risk')}</span><span>{c.t('effect')}</span><span>{c.t('status')}</span></div>
        {#each rows as tweak (tweak.id)}
          {@const isOpen = expanded === tweak.id}
          {@const status = analysis?.snapshot.tweaks?.[tweak.id]}
          {@const selectable = canWrite && tweak.kind === 'auto' && canSelect(status)}
          <div class="tweak-row" class:chosen={selected.includes(tweak.id)} id={`row-${tweak.id}`}>
            <input type="checkbox" checked={selected.includes(tweak.id)} disabled={!selectable || busy} onchange={() => toggle(tweak.id)} aria-label={c.t('selectionLabel', { name: c.tweak(tweak.id) })} />
            <button class="expand" type="button" aria-expanded={isOpen} aria-controls={isOpen ? `detail-${tweak.id}` : undefined} onclick={() => expand(tweak.id)}>
              <ChevronRight aria-hidden="true" size={16} strokeWidth={1.5} />{c.tweak(tweak.id)}
            </button>
            <span class="row-summary">{c.tweak(tweak.id, 'summary')}</span>
            <span class="signal" data-tone={tweak.risk}><span class="dot"></span>{c.t(tweak.risk)}</span>
            <span class="row-effect">{c.t(tweak.effect)}</span>
            <span class="row-status">{c.t(tweak.kind === 'auto' ? status?.state ?? 'unchecked' : tweak.kind === 'guide' ? 'manual' : 'detect')}</span>
          </div>
          {#if isOpen}
            <div id={`detail-${tweak.id}`} class="tweak-detail">
              <p>{c.tweak(tweak.id, 'details')}</p>
              {#if status?.reason}<p class="meta">{c.t(`reason.${status.reason}`)}</p>{/if}
              {#if tweak.flags.length}<ul class="flag-list">{#each tweak.flags as flag}<li>{c.t(`flag.${flag}`)}</li>{/each}</ul>{/if}
              <div class="actions">
                {#each tweak.sources as url, index}
                  <button type="button" onclick={() => openSource(tweak.id, index)}><ExternalLink aria-hidden="true" size={16} strokeWidth={1.5} />{c.t('source', { host: new URL(url).hostname })}</button>
                {/each}
                {#if selectable}<button type="button" disabled={busy} class="primary" onclick={() => review(tweak.id)}>{c.t('reviewOne')}</button>{/if}
                {#if canWrite && tweak.kind === 'auto' && (status?.state === 'applied' || status?.state === 'drifted')}
                  <button type="button" disabled={busy} onclick={() => revert(tweak.id)}>{c.t('revert')}</button>
                {/if}
              </div>
            </div>
          {/if}
        {/each}
      </div>
    </section>
  {/each}
{/if}
