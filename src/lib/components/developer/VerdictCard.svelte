<script lang="ts">
  import Icon from '../Icon.svelte';
  import type { Run, Verdict } from '../../diagnosticsProblems';

  let { verdict, runs }: { verdict: Verdict; runs: readonly Run[] } = $props();

  const icon = { waiting: 'clock', ok: 'check', warn: 'warning', bad: 'error' } as const;
  /** Oldest to newest. The height is the time it took, on a square root scale so short ones stay visible. */
  const bars = $derived(runs.filter((run) => run.result !== 'running').slice(0, 20).reverse());
  const longest = $derived(Math.max(1, ...bars.map((run) => run.totalMs ?? 0)));
</script>

<div class="ui-card verdict" data-tone={verdict.tone}>
  <span class="mark"><Icon name={icon[verdict.tone]} size={20} stroke={2} /></span>
  <div class="words" role="status">
    <strong>{verdict.title}</strong>
    {#if verdict.detail}<span>{verdict.detail}</span>{/if}
  </div>
  {#if bars.length > 2}
    <div class="bars" aria-hidden="true">
      {#each bars as run (run.id)}<i data-result={run.result} class:slow={run.slow} style:height="{Math.max(12, Math.sqrt((run.totalMs ?? 0) / longest) * 100)}%"></i>{/each}
    </div>
  {/if}
</div>

<style>
  .verdict { align-items: center; display: flex; gap: var(--s-4); margin-bottom: var(--s-6); padding: var(--s-5); }
  .mark { align-items: center; background: var(--paper-2); border-radius: 50%; color: var(--ink-mute); display: flex; flex: 0 0 auto; height: 40px; justify-content: center; width: 40px; }
  [data-tone='ok'] .mark { background: var(--success-bg); color: var(--success); }
  [data-tone='warn'] .mark { background: var(--warning-bg); color: var(--warning); }
  [data-tone='bad'] .mark { background: var(--danger-bg); color: var(--danger); }
  .words { display: flex; flex: 1; flex-direction: column; gap: 3px; min-width: 0; }
  strong { color: var(--ink); font-size: var(--fs-heading); font-weight: 600; letter-spacing: -0.01em; line-height: 1.3; overflow-wrap: anywhere; text-wrap: balance; }
  .words span { color: var(--ink-mute); font-size: var(--fs-body); line-height: 1.45; }
  .bars { align-items: flex-end; display: flex; flex: 0 0 auto; gap: 3px; height: 40px; }
  .bars i { background: var(--line-strong); border-radius: 2px; width: 4px; }
  .bars i.slow, .bars i[data-result='partial'] { background: var(--warning); }
  .bars i[data-result='failed'] { background: var(--danger); }
  .bars i[data-result='stopped'] { background: var(--line); }
  @container settings-panel (max-width: 440px) { .verdict { align-items: flex-start; flex-wrap: wrap; } .words { flex-basis: calc(100% - 60px); } .bars { margin-left: 56px; } }
</style>
