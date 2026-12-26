<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import Icon from '../Icon.svelte';
  import { MOTION_MS, motionMs } from '../../motion';
  import { formatDuration, type SpanRecord } from '../../diagnostics';
  import { stageLabel } from '../../diagnosticsInsights';
  import { STAGE_ORDER, shortDuration, type Run, type RunStage, type typicalRun } from '../../diagnosticsProblems';

  let { runs, typical, selected, onselect, onlogs, oncopy }: {
    runs: readonly Run[];
    typical: ReturnType<typeof typicalRun>;
    selected: string | null;
    onselect: (id: string | null) => void;
    onlogs?: (run: Run) => void;
    oncopy?: (run: Run) => void;
  } = $props();

  const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  const longest = $derived(Math.max(1, ...runs.flatMap((run) => run.stages.map((stage) => stage.ms ?? 0))));

  function words(stage: RunStage): string {
    if (stage.state === 'failed') return 'Failed';
    if (stage.state === 'running') return 'Running';
    if (stage.state === 'waiting') return 'Next';
    if (stage.state === 'not-reached') return 'Not reached';
    if (stage.ms == null) return 'Skipped';
    return shortDuration(stage.ms);
  }

  const failedStage = (run: Run) => run.stages.find((stage) => stage.state === 'failed');
  const summary = (run: Run) => `${clock(run.startedAt)}, ${run.resultLabel}, ${run.stages.map((stage) => `${stage.label} ${words(stage)}${stage.state === 'slow' ? ', slow' : ''}`).join(', ')}`;

  function offset(run: Run, span: SpanRecord): number {
    const total = run.totalMs ?? 0;
    return total > 0 ? Math.min(99, Math.max(0, ((span.started_at_ms - run.startedAt) / total) * 100)) : 0;
  }
  const width = (run: Run, span: SpanRecord) => (run.totalMs && span.duration_ms ? Math.min(100, Math.max(1, (span.duration_ms / run.totalMs) * 100)) : 1);
  const facts = (span: SpanRecord) => [
    span.provider, span.model, span.cache && `cache ${span.cache}`,
    (span.retry_number ?? 0) > 0 && `retry ${span.retry_number}`, (span.fallback_number ?? 0) > 0 && `fallback ${span.fallback_number}`, span.error_category,
  ].filter(Boolean).join(', ');
</script>

<div class="runs">
  <div class="cells head" aria-hidden="true">
    <span></span>
    {#each STAGE_ORDER as stage (stage.id)}<span>{stage.label}</span>{/each}
    <span class="end">Total</span><span></span>
  </div>
  {#if typical && typical.count >= 3}
    <div class="cells usual">
      <span>Usual</span>
      {#each STAGE_ORDER as stage (stage.id)}<span><b class="only-narrow">{stage.label}</b> {shortDuration(typical.stages[stage.id])}</span>{/each}
      <span class="end">{shortDuration(typical.total)}</span><span></span>
    </div>
  {/if}
  {#each runs as run (run.id)}
    {@const open = selected === run.id}
    {@const broken = failedStage(run)}
    <div class="run" data-result={run.result}>
      <button type="button" class="cells row" aria-expanded={open} aria-label={summary(run)} onclick={() => onselect(open ? null : run.id)}>
        <time>{clock(run.startedAt)}</time>
        {#each run.stages as stage (stage.id)}
          <span class="stage" data-state={stage.state}>
            <b class="only-narrow">{stage.label}</b>
            <span class="value">{#if stage.state === 'failed'}<Icon name="error" size={13} stroke={2} />{/if}{words(stage)}</span>
            <span class="track">{#if stage.ms}<i style:transform="scaleX({Math.max(0.02, stage.ms / longest)})"></i>{/if}</span>
          </span>
        {/each}
        <span class="end total">{shortDuration(run.totalMs)}</span>
        <span class="result">{run.resultLabel}</span>
        <span class="chevron" class:open><Icon name="chevronDown" size={13} /></span>
      </button>
      {#if run.error && (run.result === 'failed' || run.result === 'partial')}
        <p class="why"><strong>{broken?.label ?? 'Error'}</strong> <code>{run.error}</code></p>
      {/if}
      {#if open}
        <div class="detail" transition:slide={{ duration: motionMs(MOTION_MS.base), easing: cubicOut }}>
          <ol>
            {#each run.trace.spans as span (span.span_id)}
              <li>
                <span class="name">{stageLabel(span.stage ?? span.operation)}</span>
                <span class="line"><i class:broken={broken && (span.outcome === 'failure' || span.outcome === 'cancelled')} style:left="{offset(run, span)}%" style:width="{width(run, span)}%"></i></span>
                <span class="ms">{span.duration_ms == null ? 'Running' : formatDuration(span.duration_ms)}</span>
                {#if facts(span)}<span class="facts">{facts(span)}</span>{/if}
              </li>
            {:else}<li class="facts">No stages were recorded.</li>{/each}
          </ol>
          <div class="acts">
            {#if onlogs}<button type="button" class="btn-ghost btn-compact" onclick={() => onlogs(run)}>Logs for this dictation</button>{/if}
            {#if oncopy}<button type="button" class="btn-quiet btn-compact" onclick={() => oncopy(run)}>Copy timing</button>{/if}
          </div>
        </div>
      {/if}
    </div>
  {/each}
</div>

<style>
  .cells { align-items: center; display: grid; gap: 0 12px; grid-template-columns: 62px repeat(4, minmax(0, 1fr)) 50px 92px 14px; padding: 0 var(--s-4); }
  .head { color: var(--ink-mute); font-size: var(--fs-caption); grid-template-columns: 62px repeat(4, minmax(0, 1fr)) 50px 118px; padding-top: 11px; padding-bottom: 7px; }
  .usual { border-top: 1px solid var(--line-soft); color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; grid-template-columns: 62px repeat(4, minmax(0, 1fr)) 50px 118px; min-height: 32px; }
  .end { text-align: right; }
  .run { border-top: 1px solid var(--line-soft); }
  .row { background: transparent; border: 0; color: inherit; cursor: pointer; font: inherit; min-height: 44px; text-align: left; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); width: 100%; }
  @media (hover: hover) { .row:hover { background: var(--control-hover); } }
  .row:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  time { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .stage { display: flex; flex-direction: column; gap: 5px; min-width: 0; }
  .value { align-items: center; color: var(--ink-strong); display: flex; font-size: var(--fs-small); font-variant-numeric: tabular-nums; gap: 4px; line-height: 1.2; white-space: nowrap; }
  .track { background: var(--line-soft); border-radius: 2px; display: block; height: 3px; overflow: hidden; }
  .track i { background: var(--ink-faint); display: block; height: 100%; transform-origin: left; }
  [data-state='slow'] .value { color: var(--warning); font-weight: 600; }
  [data-state='slow'] .track i { background: var(--warning); }
  [data-state='failed'] .value { color: var(--danger); font-weight: 600; }
  [data-state='failed'] .track { background: var(--danger); }
  [data-state='failed'] .track i { background: transparent; }
  [data-state='running'] .value { color: var(--voice); }
  [data-state='waiting'] .value, [data-state='not-reached'] .value, [data-state='skipped'] .value { color: var(--ink-faint); }
  .stage[data-state='not-reached'] .track { background: transparent; }
  .total { color: var(--ink); font-size: var(--fs-small); font-variant-numeric: tabular-nums; font-weight: 600; }
  .result { color: var(--ink-mute); font-size: var(--fs-small); }
  [data-result='failed'] .result { color: var(--danger); font-weight: 600; }
  [data-result='partial'] .result { color: var(--warning); font-weight: 600; }
  [data-result='running'] .result { color: var(--voice); }
  .chevron { color: var(--ink-faint); display: flex; transition: transform var(--ui-duration-fast) var(--ui-ease-out); }
  .chevron.open { transform: rotate(180deg); }
  .why { color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.5; margin: 0; padding: 0 var(--s-4) 11px calc(var(--s-4) + 74px); }
  .why strong { color: var(--danger); font-weight: 600; margin-right: 4px; }
  [data-result='partial'] .why strong { color: var(--warning); }
  .why code { font-family: var(--mono); overflow-wrap: anywhere; user-select: text; }

  .detail { background: var(--paper-2); }
  ol { list-style: none; margin: 0; padding: 12px var(--s-4) 4px; }
  li { align-items: center; display: grid; font-size: var(--fs-small); gap: 0 12px; grid-template-columns: 110px minmax(0, 1fr) 62px; padding: 3px 0; }
  .name { color: var(--ink-strong); }
  .line { background: var(--line-soft); border-radius: 3px; height: 6px; position: relative; }
  .line i { background: var(--ink-mute); border-radius: 3px; height: 100%; position: absolute; }
  .line i.broken { background: var(--danger); }
  .ms { color: var(--ink-strong); font-variant-numeric: tabular-nums; text-align: right; }
  .facts { color: var(--ink-mute); grid-column: 2 / -1; line-height: 1.4; overflow-wrap: anywhere; }
  .acts { display: flex; flex-wrap: wrap; gap: 6px; padding: 8px var(--s-4) 14px; }
  .only-narrow { display: none; }

  @container settings-panel (max-width: 560px) {
    .head { display: none; }
    .cells { gap: 8px 12px; grid-template-columns: repeat(4, minmax(0, 1fr)); padding-bottom: 12px; padding-top: 12px; }
    .only-narrow { color: var(--ink-mute); display: block; font-size: var(--fs-caption); font-weight: 400; }
    .row time { grid-column: 1 / 3; grid-row: 1; }
    .row .result { grid-column: 3 / 4; grid-row: 1; text-align: right; white-space: nowrap; }
    .row .total { grid-column: 4 / 5; grid-row: 1; }
    .row .stage { grid-row: 2; }
    .row .chevron { display: none; }
    .usual { grid-template-columns: repeat(4, minmax(0, 1fr)); }
    .usual > span:first-child { grid-column: 1 / 4; grid-row: 1; }
    .usual .end { grid-column: 4; grid-row: 1; }
    .usual > span:last-child { display: none; }
    .value { white-space: normal; }
    .why { padding-left: var(--s-4); }
    li { grid-template-columns: 92px minmax(0, 1fr) 62px; }
    .acts button { min-height: 40px; }
  }
</style>
