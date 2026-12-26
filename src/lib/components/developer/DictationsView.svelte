<script lang="ts">
  import EmptyState from '../EmptyState.svelte';
  import Group from '../Group.svelte';
  import Segmented from '../Segmented.svelte';
  import RunList from './RunList.svelte';
  import { typicalRun, type Run } from '../../diagnosticsProblems';
  import type { AudioDiagnostics } from '../../diagnostics';

  let { runs, audio, selected, onselect, onlogs, oncopy }: {
    runs: readonly Run[];
    audio: AudioDiagnostics | null;
    selected: string | null;
    onselect: (id: string | null) => void;
    onlogs: (run: Run) => void;
    oncopy: (run: Run) => void;
  } = $props();

  let filter = $state<'all' | 'trouble'>('all');
  let limit = $state(20);
  const trouble = (run: Run) => run.result === 'failed' || run.result === 'partial' || !!run.slow;
  const matching = $derived(filter === 'all' ? runs : runs.filter(trouble));
  const heard = $derived(audio?.stream_error ? 'The microphone stopped sending sound' : audio?.would_pass_gate === false ? 'Too quiet to count as speech' : audio?.speech_detected ? 'Hearing speech' : 'Listening');
</script>

<div data-setting-target="developer-pipeline">
  {#if audio?.active}
    <div class="ui-card live">
      <div class="live-words"><strong>{heard}</strong><span>Level {audio.processed_level?.toFixed(3) ?? 'unknown'}, needs {audio.gate_rms?.toFixed(3) ?? 'unknown'}, gain {audio.microphone_gain?.toFixed(2) ?? 'unknown'}</span></div>
      <span class="meter" aria-hidden="true"><i class:quiet={audio.would_pass_gate === false} style:transform="scaleX({Math.min(1, Math.sqrt(audio.processed_level ?? 0) * 1.6)})"></i></span>
    </div>
  {/if}
  {#if runs.length}
    <Group title="Dictations since Verenu started" description="Slow means 3 seconds or more, or far longer than usual for that step.">
      {#snippet actions()}<div class="which"><Segmented value={filter} options={[{ value: 'all', label: 'All' }, { value: 'trouble', label: 'Problems' }]} label="Which dictations" onchange={(value) => (filter = value)} /></div>{/snippet}
      {#if matching.length}
        <RunList runs={matching.slice(0, limit)} typical={typicalRun(runs)} {selected} {onselect} {onlogs} {oncopy} />
        {#if matching.length > limit}<div class="more"><button type="button" class="btn-ghost btn-compact" onclick={() => (limit += 20)}>Show more</button></div>{/if}
      {:else}
        <p class="none">No dictation was slow or failed.</p>
      {/if}
    </Group>
  {:else}
    <div class="ui-card"><EmptyState icon="activity" title="No dictations yet" description="Dictate once and each step shows up here with the time it took." /></div>
  {/if}
</div>

<style>
  .live { align-items: center; display: flex; gap: var(--s-4); justify-content: space-between; margin-bottom: var(--s-6); padding: 12px var(--s-4); }
  .live-words { display: flex; flex-direction: column; gap: 2px; }
  .live strong { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .live span { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .meter { background: var(--line-soft); border-radius: 3px; flex: 0 1 180px; height: 6px; overflow: hidden; }
  .meter i { background: var(--voice); display: block; height: 100%; transform-origin: left; transition: transform 200ms linear; }
  .meter i.quiet { background: var(--ink-faint); }
  .which { flex: 0 0 auto; min-width: 164px; }
  .more { border-top: 1px solid var(--line-soft); padding: 10px var(--s-4); }
  .none { color: var(--ink-mute); font-size: 13px; margin: 0; padding: 16px var(--s-4); }
</style>
