<script lang="ts">
  import { slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import CompactSelect from '../CompactSelect.svelte';
  import Icon from '../Icon.svelte';
  import Segmented from '../Segmented.svelte';
  import { MOTION_MS, motionMs } from '../../motion';
  import { filterLogs, formatDuration, type StructuredLogEntry } from '../../diagnostics';
  import { clockTime, formatLogs, subsystemLabel } from '../../diagnosticsInsights';

  interface Props {
    logs: StructuredLogEntry[];
    query: string;
    level: string;
    subsystem: string;
    /** Only lines from one dictation. Older lines carry no id, so its time span counts too. */
    span: { id: string; label: string; from: number; to: number } | null;
    oncopy: (text: string, what: string) => void;
  }

  let { logs, query = $bindable(), level = $bindable(), subsystem = $bindable(), span = $bindable(), oncopy }: Props = $props();

  const RENDER_LIMIT = 400;
  let frozen = $state.raw<StructuredLogEntry[] | null>(null);
  let expanded = $state<string | null>(null);

  const source = $derived(frozen ?? logs);
  const waiting = $derived.by(() => {
    if (!frozen) return 0;
    const last = frozen[frozen.length - 1];
    if (!last) return logs.length;
    let fresh = 0;
    while (fresh < logs.length && logs[logs.length - 1 - fresh].timestamp_ms > last.timestamp_ms) fresh += 1;
    return fresh;
  });
  const visible = $derived(filterLogs(source, query, level, subsystem, '').filter((entry) => !span || entry.trace_id === span.id || (entry.timestamp_ms >= span.from && entry.timestamp_ms <= span.to)));
  const sources = $derived([{ value: 'all', label: 'All sources' }, ...[...new Set(source.map((entry) => entry.subsystem))].sort().map((value) => ({ value, label: subsystemLabel(value) }))]);

  interface Line { key: string; entry: StructuredLogEntry; repeat: number }
  const lines = $derived.by(() => {
    const seen = new Map<string, number>();
    const out: Line[] = [];
    for (const entry of visible.slice(-RENDER_LIMIT).reverse()) {
      const previous = out[out.length - 1];
      if (previous && previous.entry.message === entry.message && previous.entry.subsystem === entry.subsystem && previous.entry.level === entry.level) { previous.repeat += 1; continue; }
      const base = `${entry.timestamp_ms}|${entry.subsystem}|${entry.level}|${entry.message}`;
      const nth = seen.get(base) ?? 0;
      seen.set(base, nth + 1);
      out.push({ key: `${base}#${nth}`, entry, repeat: 1 });
    }
    return out;
  });
  const filtered = $derived(!!query || level !== 'all' || subsystem !== 'all' || !!span);
  const facts = (entry: StructuredLogEntry) => [
    subsystemLabel(entry.subsystem), entry.operation ?? entry.stage, entry.duration_ms != null && formatDuration(entry.duration_ms), entry.error_category,
    ...Object.entries(entry.measurements ?? {}).map(([name, value]) => `${name} ${value}`),
  ].filter(Boolean).join(', ');
</script>

<div class="logs" data-setting-target="developer-log-stream">
  <div class="bar">
    <label class="search"><Icon name="search" size={14} /><input type="search" class="ui-input" aria-label="Search logs" placeholder="Search logs" spellcheck="false" autocomplete="off" bind:value={query} /></label>
    <Segmented value={level} options={[{ value: 'all', label: 'All' }, { value: 'problems', label: 'Problems' }, { value: 'error', label: 'Errors' }]} label="Log level" onchange={(value) => (level = value)} />
    <CompactSelect value={subsystem} options={sources} label="Log source" onchange={(value) => (subsystem = value)} menuMinWidth={200} />
    <div class="acts">
      <button type="button" class="btn-ghost btn-compact" aria-pressed={!!frozen} onclick={() => (frozen = frozen ? null : logs)}><Icon name={frozen ? 'play' : 'pause'} size={13} />{frozen ? (waiting ? `Resume, ${waiting} new` : 'Resume') : 'Pause'}</button>
      <button type="button" class="btn-ghost btn-compact" disabled={!visible.length} onclick={() => oncopy(formatLogs(visible.slice(-RENDER_LIMIT * 2)), `${Math.min(visible.length, RENDER_LIMIT * 2)} lines copied.`)}><Icon name="copy" size={13} />Copy</button>
    </div>
  </div>
  {#if span}
    <div class="scope">Only the dictation at {span.label} <button type="button" class="ui-link" onclick={() => (span = null)}>Show all logs</button></div>
  {/if}

  <div class="ui-card list">
    {#each lines as line (line.key)}
      {@const entry = line.entry}
      {@const open = expanded === line.key}
      <div class="entry" data-level={entry.level}>
        <button type="button" class="line" aria-expanded={open} onclick={() => (expanded = open ? null : line.key)}>
          <time>{clockTime(entry.timestamp_ms)}</time>
          <span class="level">{entry.level}</span>
          <span class="message" class:open>{entry.message}</span>
          {#if line.repeat > 1}<span class="repeat" title="{line.repeat} identical lines in a row">{line.repeat}x</span>{/if}
        </button>
        {#if open}
          <div class="extra" transition:slide={{ duration: motionMs(MOTION_MS.fast), easing: cubicOut }}>
            <span>{facts(entry)}</span>
            <button type="button" class="ui-link" onclick={() => oncopy(formatLogs([entry]), 'Line copied.')}>Copy line</button>
          </div>
        {/if}
      </div>
    {:else}
      <p class="none">{filtered ? 'No lines match.' : 'No logs yet.'}{#if filtered} <button type="button" class="ui-link" onclick={() => { query = ''; level = 'all'; subsystem = 'all'; span = null; }}>Clear filters</button>{/if}</p>
    {/each}
  </div>
  {#if visible.length > RENDER_LIMIT}<p class="note">Showing the newest {RENDER_LIMIT} of {visible.length} lines. Search to narrow it down.</p>{/if}
</div>

<style>
  .logs { display: flex; flex-direction: column; gap: 12px; }
  .bar { align-items: center; display: flex; flex-wrap: wrap; gap: 8px; }
  .search { color: var(--ink-mute); flex: 1 1 120px; min-width: 120px; position: relative; }
  .search :global(svg) { left: 10px; pointer-events: none; position: absolute; top: 50%; transform: translateY(-50%); z-index: 1; }
  .search input { font-size: 13px; height: 32px; padding: 0 10px 0 30px; width: 100%; }
  .bar :global(.compact-select-label) { max-width: 110px; }
  .bar :global(.ui-dropdown-trigger) { min-height: 32px; }
  .acts { display: flex; gap: 6px; margin-left: auto; }
  .acts button { align-items: center; display: inline-flex; font-variant-numeric: tabular-nums; gap: 6px; min-height: 32px; }
  .scope { color: var(--ink-soft); font-size: 13px; }
  .scope button { margin-left: 6px; }
  .list { overflow: hidden; }
  .entry + .entry { border-top: 1px solid var(--line-soft); }
  .line { align-items: baseline; background: transparent; border: 0; color: inherit; cursor: pointer; display: grid; font-family: var(--mono); font-size: var(--fs-caption); gap: 10px; grid-template-columns: auto 40px minmax(0, 1fr) auto; line-height: 1.5; padding: 5px 12px; text-align: left; width: 100%; }
  @media (hover: hover) { .line:hover { background: var(--control-hover); } }
  .line:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  time { color: var(--ink-mute); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .level { color: var(--ink-mute); }
  .message { color: var(--ink-strong); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .message.open { overflow-wrap: anywhere; user-select: text; white-space: pre-wrap; }
  [data-level='error'] { background: var(--danger-bg); }
  [data-level='error'] .level { color: var(--danger); font-weight: 600; }
  [data-level='warn'] .level { color: var(--warning); font-weight: 600; }
  .repeat { color: var(--ink-mute); font-variant-numeric: tabular-nums; }
  .extra { color: var(--ink-mute); display: flex; flex-wrap: wrap; font-size: var(--fs-small); gap: 4px 14px; padding: 2px 12px 10px; }
  .extra span { overflow-wrap: anywhere; }
  .none, .note { color: var(--ink-mute); font-size: 13px; margin: 0; }
  .none { padding: 16px; }
  .note { font-size: var(--fs-small); }

  @container settings-panel (max-width: 560px) {
    .search { flex-basis: 100%; }
    .acts { margin-left: 0; }
    .line { gap: 2px 10px; grid-template-columns: auto minmax(0, 1fr) auto; min-height: 44px; padding: 8px 12px; }
    .message { grid-column: 1 / -1; grid-row: 2; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; white-space: normal; }
    .message.open { display: block; }
    .bar :global(.ui-dropdown-trigger), .acts button, .search input { min-height: 44px; }
  }
</style>
