<script lang="ts">
  import type { Copy } from '../copy';
  import type { Plan } from '../model';
  import Deltas from './Deltas.svelte';
  let { copy: c, plan, working, item, submit, close }:
    { copy: Copy; plan: Plan; working: boolean; item?: string; submit: (ids: string[], confirmDrift: boolean) => void; close: () => void } = $props();
  let excluded = $state<string[]>([]);
  let confirmed = $state(false);
  let dialog: HTMLDialogElement;
  const rows = $derived(plan.rows.filter(row => !excluded.includes(row.id)));
  const drift = $derived(rows.some(row => row.drifted));
  // Use the platform dialog for focus trapping, Escape and focus restoration.
  $effect(() => { dialog.showModal(); return () => dialog.close(); });
  function toggle(id: string) {
    excluded = excluded.includes(id) ? excluded.filter(entry => entry !== id) : [...excluded, id];
    confirmed = false;
  }
</script>

<dialog bind:this={dialog} aria-labelledby="review-title" oncancel={event => { event.preventDefault(); if (!working) close(); }}>
  <div class="dialog-content">
    <div><h2 id="review-title">{c.t(plan.action === 'apply' ? 'reviewApply' : 'reviewRevert')}</h2><p>{c.t('reviewExplanation')}</p></div>
    <ul class="ledger review-list">
      {#each plan.rows as row (row.id)}
        <li>
          <label><input type="checkbox" checked={!excluded.includes(row.id)} disabled={working} onchange={() => toggle(row.id)} />{c.tweak(row.id)}</label>
          <Deltas copy={c} changes={row.changes} />
          {#if row.reboot}<p class="meta">{c.t('flag.reboot')}</p>{/if}
          {#if row.drifted}<p class="meta">{c.t('driftWarning')}</p>{/if}
        </li>
      {/each}
    </ul>
    {#if drift}<label><input type="checkbox" bind:checked={confirmed} disabled={working} />{c.t('confirmDrift')}</label>{/if}
    {#if working}<p role="status">{item ? c.tweak(item) : c.t('working')}</p>{/if}
    <div class="actions dialog-actions">
      <button type="button" disabled={working} onclick={close}>{c.t('cancel')}</button>
      <button class="primary" type="button" disabled={!rows.length || working || (drift && !confirmed)} onclick={() => submit(rows.map(row => row.id), confirmed)}>{c.t(plan.action === 'apply' ? 'apply' : 'confirmRevert')}</button>
    </div>
  </div>
</dialog>
