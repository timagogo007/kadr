<script lang="ts">
  import type { Copy } from '../copy';
  import type { Change } from '../model';
  let { copy: c, changes }: { copy: Copy; changes: Change[] } = $props();
</script>

<dl class="deltas">
  {#each changes as change}
    <div>
      <dt>{c.t(`target.${change.target}`)}</dt>
      <dd><bdi>{c.value(change.before)}</bdi><span>→</span><bdi>{c.value(change.after)}</bdi></dd>
    </div>
  {/each}
</dl>
