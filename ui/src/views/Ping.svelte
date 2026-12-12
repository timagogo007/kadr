<script lang="ts">
  import type { Copy } from '../copy';
  import { axis, ladder, type LocalLink, type LocalReport, type Reading, type RegionalReport, type Sample } from '../ping';
  let { copy: c, run, error, disabled, measure, epic, rows, local, localLink }: {
    copy: Copy; run?: 'epic' | 'local'; error?: 'error' | 'game_running'; disabled: boolean; measure: (mode: 'epic' | 'local') => void;
    epic?: RegionalReport; rows: Reading[]; local?: LocalReport; localLink?: LocalLink | null;
  } = $props();
  const results = $derived(ladder(epic?.results ?? rows));
  const scale = $derived(axis(results));
  const link = $derived(local ? local.link : localLink);
  const dash = '—';
  const ms = (n: number | null) => n === null ? dash : c.t('unit.ms', { number: n });
  const speed = (n: number | null) => n === null ? dash : c.t('unit.megabits_per_second', { number: n });
  const percent = (n: number | null) => n === null ? dash : c.t('unit.percent', { number: n });
  const location = (id: string) => c.t(`ping.site.${id}`);
  function state(sample: Exclude<Sample, { status: 'measured' }>) {
    return sample.status === 'no_replies'
      ? c.t('ping.no_replies', { sent: sample.sent }) : c.t(`ping.${sample.status}`);
  }
</script>

{#snippet stats(sample: Sample)}
  {#if sample.status === 'measured'}
    {@const v = sample.readings}
    <dl class="ping-stats">
      <div><dt>{c.t('ping.avg')}</dt><dd>{ms(v.average_ms)}</dd></div>
      <div><dt>{c.t('ping.range')}</dt><dd>{c.t('ping.between', { min: c.num(v.min_ms), max: ms(v.max_ms) })}</dd></div>
      <div><dt>{c.t('ping.jitter')}</dt><dd>{ms(v.jitter_ms)}</dd></div>
      <div><dt>{c.t('ping.loss')}</dt><dd>{percent(v.loss_percent)}</dd></div>
    </dl>
  {:else}
    <p class="meta">{state(sample)}</p>
  {/if}
{/snippet}

<section class="panel ping-panel" aria-labelledby="ping-tests-title">
  <h2 id="ping-tests-title">{c.t('ping.tests')}</h2>
  <p>{c.t('ping.context')}</p>
  <div class="actions">
    <button class="primary" type="button" disabled={disabled} onclick={() => measure('epic')}>{c.t('ping.epicAction')}</button>
    <button type="button" disabled={disabled} onclick={() => measure('local')}>{c.t('ping.localAction')}</button>
  </div>
  <p class="meta">{c.t('ping.consent')}</p>
  <p class="meta" role="status">
    {#if run === 'epic'}{c.t('ping.runningEpic', { count: results.length })}
    {:else if run === 'local'}{c.t('ping.runningLocal')}
    {:else if error}{c.t(`ping.${error}`)}
    {:else if epic || local}{c.t('ping.finished')}
    {:else}<span class="sr-only">{c.t('ping.notStarted')}</span>{/if}
  </p>
</section>

{#if local || run === 'local'}
  <section class="panel ping-panel" aria-labelledby="ping-local-title">
    <h2 id="ping-local-title">{c.t('ping.localTitle')}</h2>
    {#if link}
      <dl class="ping-link">
        <div><dt>{c.t('ping.link')}</dt><dd>{link.medium ? c.t(`ping.medium.${link.medium}`) : dash}</dd></div>
        <div><dt>{c.t('ping.linkRates')}</dt><dd>{c.t('ping.duplex', { rx: speed(link.receive_mbps), tx: speed(link.transmit_mbps) })}</dd></div>
        <div><dt>{c.t('ping.traffic')}</dt><dd>{link.traffic_bytes_per_second === null ? dash : speed(link.traffic_bytes_per_second * 8 / 1_000_000)}</dd></div>
        {#if link.medium === 'wifi'}
          <div><dt>{c.t('ping.band')}</dt><dd>{link.wifi_band ? c.t(`ping.band.${link.wifi_band}`) : dash}</dd></div>
          <div><dt>{c.t('ping.channel')}</dt><dd>{link.wifi_channel === null ? dash : c.num(link.wifi_channel)}</dd></div>
          <div><dt>{c.t('ping.signal')}</dt><dd>{percent(link.wifi_signal_percent)}</dd></div>
        {/if}
      </dl>
      {#if link.medium === 'wifi' && (link.wifi_band === null || link.wifi_signal_percent === null || link.wifi_channel === null)}<p class="meta">{c.t('ping.wifiUnknown')}</p>{/if}
      {#if local?.traffic_warning}<p class="notice">{c.t('ping.trafficWarning')}</p>{/if}
    {:else if local || localLink === null}<p class="meta">{c.t('ping.linkUnavailable')}</p>{/if}
    <h3>{c.t('ping.gateway')}</h3>
    {#if local}
      {@render stats(local.gateway)}
      {#if local.gateway_warning}<p class="notice">{c.t('ping.gatewayWarning')}</p>{/if}
    {:else}<p class="meta">{c.t('ping.gatewayPending')}</p>{/if}
  </section>
{/if}

{#if results.length || run === 'epic'}
  <section class="panel ping-panel" aria-labelledby="ping-epic-title">
    <h2 id="ping-epic-title">{c.t('ping.epicTitle')}</h2>
    <p class="meta">{c.t('ping.method')}</p>
    {#if epic?.best}
      <div class="ping-recommendation">
        <h3>{c.t('ping.best', { site: location(epic.best) })}</h3>
        <p>{c.t('ping.matchmaking')}</p>
      </div>
    {:else if epic}<p class="meta">{c.t('ping.noBest')}</p>{/if}
    {#if results.length}
      <div class="ping-axis" aria-hidden="true"><span>{ms(0)}</span><span>{ms(scale / 2)}</span><span>{ms(scale)}</span></div>
      <ul class="ping-ladder" aria-label={c.t('ping.epicTitle')}>
        {#each results as { id, sample } (id)}
          <li class:recommended={id === epic?.best}>
            <h3>{location(id)}</h3>
            {#if sample.status === 'measured'}
              <div class="ping-track" aria-hidden="true"><span style:transform={'scaleX(' + (sample.readings.average_ms / scale) + ')'}></span></div>
            {/if}
            {@render stats(sample)}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
