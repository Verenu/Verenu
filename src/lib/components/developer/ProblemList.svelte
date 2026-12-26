<script lang="ts">
  import Disclosure from '../Disclosure.svelte';
  import { ago, clockTime } from '../../diagnosticsInsights';
  import type { Problem, ProblemAction } from '../../diagnosticsProblems';

  let { problems, now, onaction }: { problems: readonly Problem[]; now: number; onaction: (action: ProblemAction) => void } = $props();

  const seen = (problem: Problem) => {
    if (!problem.times.length) return 'Right now';
    const last = ago(problem.lastSeen, now);
    return problem.count === 1 ? `Once, ${last}` : `${problem.count} times, last ${last}`;
  };
</script>

{#each problems as problem (problem.id)}
  <article class="problem" class:quiet={!problem.current} data-severity={problem.severity}>
    <header>
      <i class="ui-dot" class:ui-dot--bad={problem.current && problem.severity === 'bad'} class:ui-dot--warn={problem.current && problem.severity === 'warn'} aria-hidden="true"></i>
      <h3>{problem.title}</h3>
      <span class="seen">{seen(problem)}</span>
    </header>
    <div class="body">
      <code class="error">{problem.error}</code>
      {#if problem.cause}<p>{problem.cause}</p>{/if}
      <div class="actions">
        <button type="button" class="btn-ghost btn-compact" onclick={() => onaction(problem.action)}>{problem.action.label}</button>
        {#if problem.times.length > 1}
          <Disclosure label="When it happened" id="problem-{problem.id.replace(/\W+/g, '-')}">
            <p class="times">{problem.times.slice(0, 12).map((time) => clockTime(time)).join(', ')}{problem.times.length > 12 ? ', and earlier' : ''}</p>
          </Disclosure>
        {/if}
      </div>
    </div>
  </article>
{/each}

<style>
  .problem { padding: 14px var(--s-4); }
  .problem + .problem { border-top: 1px solid var(--line-soft); }
  header { align-items: baseline; display: flex; gap: 10px; }
  header .ui-dot { transform: translateY(-1px); }
  h3 { color: var(--ink); flex: 1; font-size: var(--fs-body); font-weight: 600; line-height: 1.4; margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .quiet h3 { color: var(--ink-strong); font-weight: 500; }
  .seen { color: var(--ink-mute); flex: 0 0 auto; font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .body { padding-left: 17px; }
  .error { background: var(--paper-2); border-radius: var(--r-xs); color: var(--ink-strong); display: block; font-family: var(--mono); font-size: var(--fs-small); line-height: 1.5; margin-top: 8px; max-height: 7.5em; overflow: auto; overflow-wrap: anywhere; padding: 7px 10px; user-select: text; white-space: pre-wrap; }
  p { color: var(--ink-soft); font-size: 13px; line-height: 1.5; margin: 8px 0 0; max-width: 66ch; text-wrap: pretty; }
  .actions { align-items: flex-start; display: flex; flex-wrap: wrap; gap: 6px 14px; margin-top: 10px; }
  .actions p.times { font-size: var(--fs-small); font-variant-numeric: tabular-nums; margin: 0; padding: 2px 0 4px; }

  @container settings-panel (max-width: 440px) {
    header { flex-wrap: wrap; }
    h3 { flex-basis: calc(100% - 30px); }
    .seen { padding-left: 17px; }
    .body { padding-left: 0; }
    .actions :global(.disclosure-trigger) { min-height: 44px; }
  }
</style>
