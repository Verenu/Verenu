<script lang="ts">
  import { untrack } from 'svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import { invoke } from '../../tauri';
  import { modalFocusTrap } from '../../modalFocus';
  import { portal } from '../../portal';
  import { modalBackdrop, modalCard, MOTION_PX, motionPx } from '../../motion';
  import { CATEGORIES, LEVELS, TONES, labelProblem, startingLabel, type BenchmarkCandidate } from '../../cleanupBenchmark';

  let { candidate, onclose, onsaved }: {
    candidate: BenchmarkCandidate;
    onclose: () => void;
    onsaved: () => void;
  } = $props();

  let label = $state(untrack(() => startingLabel(candidate)));
  let busy = $state(false);
  let failure = $state('');
  let first = $state<HTMLButtonElement | null>(null);
  const problem = $derived(labelProblem(label, candidate));

  function toggleCategory(value: string) {
    label.categories = label.categories.includes(value) ? label.categories.filter((own) => own !== value) : [...label.categories, value];
  }

  async function run(command: string, args: Record<string, unknown>) {
    busy = true;
    failure = '';
    try { await invoke(command, args); onsaved(); }
    catch (error) { failure = String(error).slice(0, 200); }
    finally { busy = false; }
  }
</script>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape' && !event.defaultPrevented && !busy) onclose(); }} />
<button type="button" class="ui-modal-backdrop case-backdrop" aria-label="Close benchmark case" use:portal disabled={busy}
  onclick={onclose} in:modalBackdrop={{ duration: 180 }} out:modalBackdrop={{ duration: 160 }}></button>
<div class="ui-modal-card ui-modal-card--portalled case" use:portal
  use:modalFocusTrap={{ active: true, initialFocus: () => first, restoreFocus: () => null }}
  role="dialog" aria-modal="true" aria-labelledby="case-title" tabindex="-1"
  in:modalCard={{ duration: 220, distance: motionPx(MOTION_PX.panel), scaleFrom: 0.97 }}
  out:modalCard={{ duration: 160, distance: motionPx(MOTION_PX.nudge), scaleFrom: 0.985 }}>
  <div class="ui-modal-head"><h2 id="case-title" class="ui-modal-title">Benchmark case</h2></div>
  <div class="ui-modal-body body">
    <section><h3>You said</h3><p class="text">{candidate.raw}</p></section>
    <section><h3>Verenu wrote</h3><p class="text">{candidate.output}</p></section>
    <div class="choices" role="group" aria-label="Was the cleanup right?">
      <button bind:this={first} type="button" class="choice" aria-pressed={label.verdict === 'bad'} onclick={() => (label.verdict = 'bad')}>Bad cleanup</button>
      <button type="button" class="choice" aria-pressed={label.verdict === 'good'} onclick={() => (label.verdict = 'good')}>Good cleanup</button>
    </div>
    {#if label.verdict === 'bad'}
      <label class="field">It should have said<textarea bind:value={label.expected} rows="5" disabled={busy}></textarea></label>
    {/if}
    <section>
      <h3>What makes it hard</h3>
      <div class="choices">
        {#each CATEGORIES as category (category.value)}
          <button type="button" class="choice" aria-pressed={label.categories.includes(category.value)} onclick={() => toggleCategory(category.value)}>{category.label}</button>
        {/each}
      </div>
    </section>
    {#if !candidate.intensity || !candidate.profile}
      <section>
        <h3>Cleanup level and tone</h3>
        <div class="choices">
          {#if !candidate.intensity}<CompactSelect value={label.intensity ?? ''} options={[{ value: '', label: 'Choose a level' }, ...LEVELS]} label="Cleanup level" onchange={(value) => (label.intensity = value || null)} openAbove />{/if}
          {#if !candidate.profile}<CompactSelect value={label.profile ?? ''} options={[{ value: '', label: 'Choose a tone' }, ...TONES]} label="Tone" onchange={(value) => (label.profile = value || null)} openAbove />{/if}
        </div>
      </section>
    {/if}
    <label class="field">Note, optional<input type="text" value={label.note ?? ''} oninput={(event) => (label.note = event.currentTarget.value)} disabled={busy} /></label>
    {#if failure}<Callout severity="error" title="The case was not saved" compact>{failure}</Callout>{/if}
  </div>
  <div class="ui-modal-foot">
    {#if problem}<p class="problem" role="status">{problem}</p>{/if}
    <div class="ui-modal-actions">
      {#if candidate.label}<button type="button" class="btn-danger" disabled={busy} onclick={() => void run('delete_benchmark_label', { id: candidate.id })}>Remove</button>{/if}
      <button type="button" class="btn-ghost" disabled={busy} onclick={onclose}>Cancel</button>
      <button type="button" class="btn-primary" disabled={busy || !!problem} onclick={() => void run('save_benchmark_label', { id: candidate.id, label: $state.snapshot(label) })}>Save case</button>
    </div>
  </div>
</div>

<style>
  .case-backdrop { border:0; cursor:default; padding:0; z-index:170; }
  .case { --ui-modal-w:560px; z-index:171; }
  .body { display:grid; gap:16px; max-height:min(66vh, 620px); }
  h3, .field { margin:0; font-size:12px; font-weight:500; color:var(--ink-mute); }
  .text { margin:5px 0 0; font-size:13px; line-height:1.5; color:var(--ink); white-space:pre-wrap; overflow-wrap:anywhere; max-height:150px; overflow-y:auto; }
  .field { display:grid; gap:6px; }
  textarea, input { box-sizing:border-box; width:100%; padding:9px 11px; border:1px solid var(--line); border-radius:var(--r-sm); background:var(--paper); color:var(--ink); font:13px/1.5 var(--sans); }
  textarea { resize:vertical; min-height:96px; }
  textarea:focus-visible, input:focus-visible { outline:2px solid var(--ink-strong); outline-offset:1px; }
  .choices { display:flex; flex-wrap:wrap; gap:8px; margin-top:2px; }
  section .choices { margin-top:8px; }
  .choice { padding:6px 12px; border:1px solid var(--line); border-radius:var(--r-sm); background:none; color:var(--ink-soft); font:12.5px var(--sans); cursor:pointer; transition:background var(--ui-duration-fast, 150ms) ease, color var(--ui-duration-fast, 150ms) ease; }
  .choice:hover { background:var(--control-hover); }
  .choice[aria-pressed='true'] { border-color:var(--ink-strong); color:var(--ink); background:var(--control-hover); font-weight:500; }
  .choice:focus-visible { outline:2px solid var(--ink-strong); outline-offset:2px; }
  .problem { margin:0 0 10px; font-size:12px; color:var(--ink-mute); }
</style>
