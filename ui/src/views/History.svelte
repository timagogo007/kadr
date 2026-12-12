<script lang="ts">
  import type { Copy } from '../copy';
  import type { History } from '../model';
  import Deltas from './Deltas.svelte';
  let { copy: c, history, canWrite, busy, loading, reload, revert }:
    { copy: Copy; history?: History; canWrite: boolean; busy: boolean; loading: boolean; reload: () => void; revert: (id: string | null) => void } = $props();
</script>

<div class="actions">
  <button type="button" disabled={busy || loading} onclick={reload}>{c.t('reloadHistory')}</button>
  {#if canWrite && history?.rows.some(row => row.active)}<button type="button" disabled={busy || loading} onclick={() => revert(null)}>{c.t('rollbackAll')}</button>{/if}
</div>
{#if loading}<p role="status">{c.t('loadingHistory')}</p>{/if}
{#if history}
  <div class="panel compact"><span class="signal" data-tone={history.baseline ? 'safe' : 'test_first'}><span class="dot"></span>{c.t(history.baseline ? 'baselineReady' : 'baselineUnavailable')}</span></div>
  {#if history.incomplete}<p class="notice" role="status">{c.t('incompleteHistory')}</p>{/if}
  {#if history.rows.length}
    <ol class="ledger">
      {#each history.rows as row (row.sequence)}
        <li class="history-entry">
          <div class="section-head"><div><p class="meta">{c.date(row.when)} · {c.t(row.action === 'apply' ? 'applied' : 'reverted')}</p><h2>{c.tweak(row.id)}</h2></div>
            {#if canWrite && row.active}<button type="button" disabled={busy || loading} onclick={() => revert(row.id)}>{c.t('revert')}</button>{/if}
          </div>
          <Deltas copy={c} changes={row.changes} />
        </li>
      {/each}
    </ol>
  {:else}<section class="panel empty"><h2>{c.t('noHistory')}</h2><p>{c.t('noHistoryBody')}</p></section>{/if}
{/if}
