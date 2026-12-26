<script lang="ts">
  import Group from '../Group.svelte';
  import Row from '../Row.svelte';
  import Toggle from '../Toggle.svelte';
  import { formatBytes, formatDuration, formatRate, runtimeModelLabel, type DiagnosticsSnapshot, type FrontendIpcMetric } from '../../diagnostics';
  import { operationRows } from '../../diagnosticsInsights';
  import TrendChart from './TrendChart.svelte';

  let { snapshot, frontend, keepMeasuring, onkeep }: {
    snapshot: DiagnosticsSnapshot;
    frontend: FrontendIpcMetric[];
    /** Measuring normally stops when this page closes. */
    keepMeasuring: boolean;
    onkeep: (on: boolean) => void;
  } = $props();

  let allOperations = $state(false);

  const resource = $derived(snapshot.current_resource ?? null);
  const samples = $derived(snapshot.resource_samples.slice(-60));
  const memory = $derived(samples.filter((s) => s.snapshot.resident_bytes != null).map((s) => ({ at: s.observed_at_ms, value: s.snapshot.resident_bytes as number })));
  const cpu = $derived(samples.filter((s) => s.snapshot.cpu_percent != null).map((s) => ({ at: s.observed_at_ms, value: s.snapshot.cpu_percent as number })));
  const children = $derived([...(resource?.child_processes ?? [])].sort((a, b) => (b.resident_bytes ?? 0) - (a.resident_bytes ?? 0)));
  const maxChild = $derived(Math.max(1, ...children.map((c) => c.resident_bytes ?? 0)));
  const operations = $derived(operationRows(snapshot, frontend));
  const shown = $derived(allOperations ? operations.slice(0, 60) : operations.slice(0, 8));

  const facts = $derived(
    [
      ['Local transcription', runtimeModelLabel(snapshot.runtime.local_stt)],
      ['Local cleanup', runtimeModelLabel(snapshot.runtime.local_llm)],
      ['Cleanup cache', snapshot.runtime.cleanup_cache?.entry_count != null ? `${snapshot.runtime.cleanup_cache.entry_count} entries` : null],
      ['Paired devices', snapshot.runtime.sync?.peer_count != null ? String(snapshot.runtime.sync.peer_count) : null],
      ['Window manager', snapshot.runtime.window_chrome?.compositor],
      ['Threads', resource?.thread_count != null ? String(resource.thread_count) : null],
      ['Disk', resource?.read_bytes_per_sec != null ? `${formatRate(resource.read_bytes_per_sec, ' B/s')} read, ${formatRate(resource.write_bytes_per_sec, ' B/s')} written` : null],
    ].filter((row): row is [string, string] => Boolean(row[1])),
  );
</script>

<div data-setting-target="developer-resources">
  <div class="ui-card charts">
    <section>
      <h3>Memory</h3>
      <p><strong>{resource?.resident_bytes == null ? 'Measuring' : formatBytes(resource.resident_bytes)}</strong>{#if resource?.peak_resident_bytes != null}<span>highest {formatBytes(resource.peak_resident_bytes)}</span>{/if}</p>
      <TrendChart points={memory} format={formatBytes} label="Memory over time" height={76} baseline="min" />
    </section>
    <section>
      <h3>Processor</h3>
      <p><strong>{resource?.cpu_percent == null ? 'Measuring' : `${resource.cpu_percent.toFixed(1)}%`}</strong></p>
      <TrendChart points={cpu} format={(v) => `${v.toFixed(1)}%`} label="Processor use over time" height={76} />
    </section>
  </div>

  <Group>
    <Row label="Keep measuring when this page is closed" description="Lets you use Verenu normally, then come back and see what it cost.">
      <Toggle checked={keepMeasuring} onchange={onkeep} label="Keep measuring when this page is closed" />
    </Row>
  </Group>

  {#if children.length}
    <Group title="Helper processes">
      {#each children as child, i (`${child.label}-${child.pid ?? i}`)}
        <div class="process">
          <span class="name">{child.label}</span>
          <span class="track" aria-hidden="true"><i style:transform="scaleX({(child.resident_bytes ?? 0) / maxChild})"></i></span>
          <span class="number strong">{formatBytes(child.resident_bytes)}</span>
          <span class="number">{child.cpu_percent == null ? '' : `${child.cpu_percent.toFixed(1)}%`}</span>
        </div>
      {/each}
    </Group>
  {/if}

  {#if operations.length}
    <Group title="Where Verenu spends time" description="Work since Verenu started, longest total first.">
      <div class="scroll">
        <table>
          <thead><tr><th scope="col">Operation</th><th scope="col">Total</th><th scope="col">Runs</th><th scope="col">Usual</th><th scope="col">Slowest 5%</th><th scope="col">Failed</th></tr></thead>
          <tbody>
            {#each shown as op (op.operation)}
              <tr>
                <th scope="row">{op.operation}</th>
                <td class="strong">{formatDuration(op.total_duration_ms)}</td>
                <td>{op.calls}</td>
                <td>{op.average_duration_ms == null ? '' : formatDuration(op.average_duration_ms)}</td>
                <td>{op.p95_duration_ms == null ? '' : formatDuration(op.p95_duration_ms)}</td>
                <td class:bad={op.failure_count > 0}>{op.failure_count}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      {#if operations.length > 8}<div class="more"><button type="button" class="btn-quiet btn-compact" onclick={() => (allOperations = !allOperations)}>{allOperations ? 'Show fewer' : `Show all ${operations.length}`}</button></div>{/if}
    </Group>
  {/if}

  {#if facts.length}
    <Group title="Current state">
      <dl>{#each facts as [label, value] (label)}<div><dt>{label}</dt><dd>{value}</dd></div>{/each}</dl>
    </Group>
  {/if}
</div>

<style>
  .charts { display: grid; grid-template-columns: 1fr 1fr; margin-bottom: var(--s-6); overflow: hidden; }
  .charts section { min-width: 0; padding: var(--s-4); }
  .charts section + section { border-left: 1px solid var(--line-soft); }
  h3 { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; margin: 0; }
  .charts p { align-items: baseline; color: var(--ink-mute); display: flex; font-size: var(--fs-small); font-variant-numeric: tabular-nums; gap: 10px; margin: 2px 0 10px; }
  .charts strong { color: var(--ink); font-size: var(--fs-heading); font-weight: 600; letter-spacing: -0.01em; }

  .process { align-items: center; display: grid; gap: 14px; grid-template-columns: minmax(0, 200px) minmax(0, 1fr) 76px 52px; min-height: 40px; padding: 6px var(--s-4); }
  .process + .process { border-top: 1px solid var(--line-soft); }
  .name { color: var(--ink-strong); font-size: 13px; overflow-wrap: anywhere; }
  .track { background: var(--line-soft); border-radius: 3px; height: 6px; overflow: hidden; }
  .track i { background: var(--ink-faint); display: block; height: 100%; transform-origin: left; }
  .number { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; text-align: right; }

  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; font-size: var(--fs-small); font-variant-numeric: tabular-nums; width: 100%; }
  thead th { color: var(--ink-mute); font-size: var(--fs-caption); font-weight: 400; padding-bottom: 6px; padding-top: 11px; text-align: right; white-space: nowrap; }
  th, td { padding: 7px 8px; }
  tr > :first-child { padding-left: var(--s-4); text-align: left; }
  tr > :last-child { padding-right: var(--s-4); }
  tbody tr { border-top: 1px solid var(--line-soft); }
  tbody th { color: var(--ink-strong); font-family: var(--mono); font-size: var(--fs-caption); font-weight: 400; min-width: 150px; overflow-wrap: anywhere; }
  td { color: var(--ink-mute); text-align: right; white-space: nowrap; }
  .strong { color: var(--ink-strong); font-weight: 500; }
  td.bad { color: var(--danger); font-weight: 600; }
  .more { border-top: 1px solid var(--line-soft); padding: 8px calc(var(--s-4) - 8px); }

  dl { margin: 0; padding: 6px 0; }
  dl div { display: flex; font-size: 13px; gap: 16px; justify-content: space-between; padding: 6px var(--s-4); }
  dt { color: var(--ink-mute); }
  dd { color: var(--ink-strong); margin: 0; min-width: 0; overflow-wrap: anywhere; text-align: right; }

  @container settings-panel (max-width: 440px) {
    .charts { grid-template-columns: 1fr; }
    .charts section + section { border-left: 0; border-top: 1px solid var(--line-soft); }
    .process { grid-template-columns: minmax(0, 1fr) 76px 48px; }
    .process .track { display: none; }
    /* Total, runs and failures say enough here. The rest needs a wider window. */
    tr > :nth-child(4), tr > :nth-child(5) { display: none; }
    tbody th { min-width: 0; }
  }
</style>
