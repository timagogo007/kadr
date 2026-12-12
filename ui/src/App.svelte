<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { Activity, ClipboardList, Gauge, Info, Monitor, Network, Settings2 } from 'lucide-svelte';
  import * as bridge from './bridge';
  import { copyFor } from './copy';
  import { canSelect, decodeSettings, safeIds, type Analysis, type Batch, type Bootstrap, type Diff, type Screen, type Selection, type Settings, type Step, type Plan, type History as Ledger } from './model';
  import Overview from './views/Overview.svelte';
  import Ping from './views/Ping.svelte';
  import type { LocalLink, LocalReport, Reading, RegionalReport } from './ping';
  import Catalog from './views/Catalog.svelte';
  import Review from './views/Review.svelte';
  import History from './views/History.svelte';

  const primary = [ ['overview', Monitor], ['fps', Gauge], ['ping', Network], ['benchmark', Activity], ['history', ClipboardList] ] as const;
  const secondary = [ ['settings', Settings2], ['about', Info] ] as const;
  let screen: Screen = $state('overview');
  let settings = $state<Settings>(decodeSettings((window as Window & { __KADR_INITIAL__?: unknown }).__KADR_INITIAL__));
  let boot = $state.raw<Bootstrap>();
  let c = $derived(copyFor(settings.language));
  let startup = $state(true);
  let analysis = $state.raw<Analysis>();
  let diff = $state.raw<Diff>();
  let scanning = $state(false);
  let step = $state<Step>();
  let error = $state<string>();
  let note = $state<string>();
  let heading: HTMLHeadingElement;
  let resultHeading = $state<HTMLHeadingElement>();
  let viewport: HTMLElement;
  let selected = $state<string[]>([]);
  let options = $state<Selection>({ game_settings: false, visual_changes: false });
  let fromBulk = $state(false);
  let expanded = $state<string>();
  let pending = $state(false);
  let plan = $state.raw<Plan>();
  let executing = $state(false);
  let executingId = $state<string>();
  let batch = $state.raw<Batch>();
  let ledger = $state.raw<Ledger>();
  let readingHistory = $state(false);
  let saving = $state(false);
  let ready = $derived(!!boot && !startup);
  let canWrite = $derived(boot?.can_write === true);
  let items = $derived(boot?.catalog.filter(t => t.category === screen) ?? []);
  let pingRun = $state<'epic' | 'local'>();
  let pingError = $state<'error' | 'game_running'>();
  let pingRows = $state.raw<Reading[]>([]);
  let epic = $state.raw<RegionalReport>();
  let local = $state.raw<LocalReport>();
  let localLink = $state.raw<LocalLink | null>();
  let busy = $derived(scanning || pending || executing || !!pingRun);

  async function measure(mode: 'epic' | 'local') {
    if (!ready || busy) return;
    pingRun = mode;
    pingError = undefined;
    try {
      if (mode === 'epic') {
        epic = undefined;
        pingRows = [];
        epic = await bridge.measureEpic(reading => { if (pingRun === 'epic') pingRows = [...pingRows, reading]; });
      } else {
        local = undefined;
        localLink = undefined;
        local = await bridge.measureLocal(link => { if (pingRun === 'local') localLink = link; });
      }
    } catch (reason) { pingError = reason === 'game_running' ? 'game_running' : 'error'; }
    finally { pingRun = undefined; }
  }

  onMount(() => { void start(); });
  $effect(() => {
    document.documentElement.lang = settings.language;
    document.documentElement.dataset.theme = settings.theme;
  });

  function clearNotice() { error = undefined; note = undefined; }
  async function start() {
    clearNotice(); startup = true;
    try { boot = await bridge.bootstrap(); settings = decodeSettings(boot.settings); }
    catch { error = 'startupError'; }
    finally { startup = false; }
  }

  async function navigate(next: Screen) {
    if (screen === next) return;
    screen = next; clearNotice(); selected = []; fromBulk = false; expanded = undefined;
    await tick(); viewport.scrollTop = 0; heading.focus();
    if (next === 'history' && ready) void reloadHistory();
  }

  async function openTweak(id: string) {
    const item = boot?.catalog.find(t => t.id === id);
    if (!item) return;
    await navigate(item.category);
    expanded = id;
    await tick();
    const row = document.getElementById(`row-${id}`);
    row?.scrollIntoView({ block: 'start' });
    row?.querySelector('button')?.focus({ preventScroll: true });
  }

  async function check() {
    if (!ready || busy) return;
    clearNotice(); step = undefined; scanning = true; selected = []; fromBulk = false; batch = undefined;
    try { ({ analysis, diff } = await bridge.analyze(progress => { step = progress; })); }
    catch { error = 'scanError'; }
    finally { scanning = false; await tick(); if (screen === 'overview') heading.focus(); }
  }

  function toggle(id: string) {
    fromBulk = false;
    selected = selected.includes(id) ? selected.filter(item => item !== id) : [id];
  }

  function setOption(key: keyof Selection, value: boolean) {
    options = { ...options, [key]: value };
    if (fromBulk) selected = safeIds(items, analysis, options);
  }

  function chooseSafe() {
    clearNotice(); selected = safeIds(items, analysis, options); fromBulk = true;
    if (!selected.length) note = 'noSafe';
  }

  async function loadPlan(getPlan: () => Promise<Plan>) {
    if (!canWrite || busy) return;
    clearNotice(); batch = undefined; pending = true;
    try { const result = await getPlan(); if (result.rows.length) plan = result; else note = 'noSafe'; }
    catch (reason) { error = reason === 'profile_conflict' ? 'profileConflict' : reason === 'power_conflict' ? 'powerConflict' : reason === 'single_change' ? 'singleChange' : 'previewError'; }
    finally { pending = false; }
  }

  async function review(id?: string) {
    const ids = id ? [id] : selected;
    if (ids.length) await loadPlan(() => bridge.previewApply([...ids], id === undefined && fromBulk, { ...options }));
  }

  async function fixSafe() {
    const ids = new Set(analysis?.checks.flatMap(check => check.outcome.status === 'finding' && check.remedy.kind === 'tweak' ? [check.remedy.id] : []));
    const chosen = safeIds(boot?.catalog ?? [], analysis, options).filter(id => ids.has(id));
    if (chosen.length) await loadPlan(() => bridge.previewApply(chosen, true, { ...options }));
  }

  async function revert(id: string | null) { await loadPlan(() => bridge.previewRevert(id)); }

  async function execute(ids: string[], confirmDrift: boolean) {
    if (!plan || executing) return;
    executing = true; executingId = undefined;
    try {
      const result = await bridge.execute(plan, ids, confirmDrift, id => { executingId = id; });
      batch = result.batch;
      if (result.analysis) analysis = result.analysis;
      selected = selected.filter(id => !ids.includes(id) && canSelect(analysis?.snapshot.tweaks?.[id]));
    } catch (reason) { error = reason === 'profile_conflict' ? 'profileConflict' : reason === 'power_conflict' ? 'powerConflict' : 'executeError'; }
    finally { executing = false; plan = undefined; await tick(); if (batch) resultHeading?.focus(); }
    if (screen === 'history') await reloadHistory(false);
  }

  async function reloadHistory(reset = true) {
    if (readingHistory) return;
    if (reset) clearNotice();
    readingHistory = true;
    try { ledger = await bridge.history(); }
    catch { error = 'historyError'; }
    finally { readingHistory = false; }
  }

  async function setting(patch: Partial<Settings>) {
    if (!ready || saving) return;
    const previous = $state.snapshot(settings);
    clearNotice(); saving = true; settings = { ...settings, ...patch };
    try { settings = decodeSettings(await bridge.saveSettings($state.snapshot(settings))); }
    catch { settings = previous; error = 'settingsError'; }
    finally { saving = false; }
  }

  async function exportReport() {
    clearNotice();
    try { if (await bridge.exportReport()) note = 'reportSaved'; }
    catch { error = 'exportError'; }
  }

</script>

<svelte:head><title>{c.t('app')}</title></svelte:head>
<a class="skip" href="#main-content">{c.t('skip')}</a>
<div class="shell">
  <aside class="sidebar">
    <div class="brand">
      <svg width="28" height="28" viewBox="0 0 28 28" aria-hidden="true">
        <rect x="0" y="0" width="28" height="28" rx="6" class="mark-ground" />
        <path d="M4 17h3l3-8 3 11 3-6h8" class="mark-trace" fill="none" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round" />
      </svg>
      <div>{c.t('app')}<span>{c.t('workspace')}</span></div>
    </div>
    <nav class="nav" aria-label={c.t('nav')}>
      <div class="nav-main">{#each primary as [id, Icon]}
        <button type="button" aria-current={screen === id ? 'page' : undefined} onclick={() => navigate(id)}><Icon size={16} strokeWidth={1.5} aria-hidden="true" />{c.t(id)}</button>
      {/each}</div>
      <div class="nav-foot">{#each secondary as [id, Icon]}
        <button type="button" aria-current={screen === id ? 'page' : undefined} onclick={() => navigate(id)}><Icon size={16} strokeWidth={1.5} aria-hidden="true" />{c.t(id)}</button>
      {/each}</div>
    </nav>
  </aside>

  <main id="main-content" bind:this={viewport} tabindex="-1">
    <div class="page">
      <header class="page-head"><h1 bind:this={heading} tabindex="-1">{c.t(screen)}</h1><p>{c.t(`${screen}Intro`)}</p></header>
      {#if error}
        <div class="notice" role="alert">{c.t(error)}{#if error === 'startupError'}<button type="button" onclick={start}>{c.t('tryAgain')}</button>{/if}</div>
      {/if}
      {#if startup || pending || note}<p class="meta" role="status">{c.t(note ?? (startup ? 'loading' : 'working'))}</p>{/if}
      {#if batch && (screen === 'overview' || screen === 'fps' || screen === 'ping' || screen === 'history')}
        <section class="panel" aria-labelledby="result-heading">
          <div class="section-head"><h2 tabindex="-1" bind:this={resultHeading} id="result-heading">{c.t('result')}</h2><button type="button" onclick={() => { batch = undefined; heading.focus(); }}>{c.t('close')}</button></div>
          <ul class="plain-list">{#each batch.results as row (row.id)}
            <li>{c.tweak(row.id)} · {c.t(row.status)}{row.reason ? ` · ${c.t(`reason.${row.reason}`)}` : ''}</li>
          {/each}</ul>
          {#if batch.reboot}<p class="signal" data-tone="test_first"><span class="dot"></span>{c.t('restartRequired')}</p>{/if}
          {#if batch.restore === 'unavailable'}<p>{c.t('restoreUnavailable')}</p>{/if}
        </section>
      {/if}
      {#if screen === 'overview'}
        <Overview copy={c} {analysis} {diff} {scanning} {step} {ready} {check} {exportReport} {openTweak} fix={fixSafe}
          canFix={canWrite && safeIds(boot?.catalog ?? [], analysis, options).some(id => analysis?.checks.some(check => check.outcome.status === 'finding' && check.remedy.kind === 'tweak' && check.remedy.id === id))} />
      {:else if screen === 'fps' || screen === 'ping'}
        {#if screen === 'ping'}
          <Ping copy={c} run={pingRun} error={pingError} disabled={!ready || busy} {measure} {epic} rows={pingRows} {local} {localLink} />
        {/if}
        <Catalog copy={c} {items} {analysis} {canWrite} {selected} {options} {expanded} {busy} {toggle} {setOption} {chooseSafe} {review} {revert}
          expand={id => { expanded = expanded === id ? undefined : id; }} />
      {:else if screen === 'benchmark'}
        <section class="panel empty"><h2>{c.t('benchmarkEmpty')}</h2><p>{c.t('benchmarkEmptyBody')}</p></section>
      {:else if screen === 'history'}
        <History copy={c} history={ledger} {canWrite} {busy} loading={readingHistory} reload={() => reloadHistory()} {revert} />
      {:else if screen === 'settings'}
        <section class="panel preferences" aria-label={c.t('settings')}>
          <div class="preference"><label for="language">{c.t('language')}</label><select id="language" disabled={!ready || saving} value={settings.language} onchange={e => setting({ language: e.currentTarget.value === 'ru' ? 'ru' : 'en' })}>
            <option value="en" lang="en">{c.t('languageEnglish')}</option><option value="ru" lang="ru">{c.t('languageRussian')}</option>
          </select></div>
          <div class="preference"><label for="theme">{c.t('theme')}</label><select id="theme" disabled={!ready || saving} value={settings.theme} onchange={e => setting({ theme: e.currentTarget.value === 'light' ? 'light' : 'dark' })}>
            <option value="dark">{c.t('dark')}</option><option value="light">{c.t('light')}</option>
          </select></div>
          <div class="preference restore"><div><label for="restore">{c.t('restorePoint')}</label><p class="meta" id="restore-status">{c.t('restorePointPending')}</p></div><input id="restore" type="checkbox" checked={settings.restore_point} disabled aria-describedby="restore-status" /></div>
          <div class="preference"><div><h2>{c.t('data')}</h2><p class="meta">{c.t('localStorage')}</p></div><code>%ProgramData%\Kadr</code></div>
        </section>
      {:else}
        <section class="panel empty"><h2>{c.t('app')}</h2>{#if boot}<p>{c.t('version', { version: boot.version })}</p>{/if}<p>{c.t('notAffiliated')}</p></section>
        <section aria-labelledby="excluded-title"><h2 id="excluded-title">{c.t('exclusions')}</h2><ul class="plain-list">
          {#each ['exclusionSecurity', 'exclusionTimers', 'exclusionMemory', 'exclusionNetwork'] as key}<li>{c.t(key)}</li>{/each}
        </ul></section>
      {/if}
    </div>
  </main>
</div>

{#if plan}<Review copy={c} {plan} working={executing} item={executingId} submit={execute} close={() => { plan = undefined; }} />{/if}
