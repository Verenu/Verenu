<script lang="ts">
  import { untrack } from 'svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Dialog from '../Dialog.svelte';
  import { invoke } from '../../tauri';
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

<Dialog title="Benchmark case" width={560} {busy} initialFocus={() => first} restoreFocus={() => null} {onclose}>
  <div class="body">
    <section><h3>You said</h3><p class="text">{candidate.raw}</p></section>
    <section><h3>Verenu wrote</h3><p class="text">{candidate.output}</p></section>
    <div class="choices" role="group" aria-label="Was the cleanup right?">
      <button bind:this={first} type="button" class="choice" aria-pressed={label.verdict === 'bad'} onclick={() => (label.verdict = 'bad')}>Bad cleanup</button>
      <button type="button" class="choice" aria-pressed={label.verdict === 'good'} onclick={() => (label.verdict = 'good')}>Good cleanup</button>
    </div>
    {#if label.verdict === 'bad'}
      <label class="field">It should have said<textarea class="ui-input" bind:value={label.expected} rows="5" disabled={busy}></textarea></label>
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
    <label class="field">Note, optional<input type="text" class="ui-input" value={label.note ?? ''} oninput={(event) => (label.note = event.currentTarget.value)} disabled={busy} /></label>
    {#if failure}<Callout severity="error" title="The case was not saved" compact>{failure}</Callout>{/if}
  </div>
  {#snippet footer()}
    {#if problem}<p class="problem" role="status">{problem}</p>{/if}
    {#if candidate.label}<button type="button" class="btn-danger" disabled={busy} onclick={() => void run('delete_benchmark_label', { id: candidate.id })}>Remove</button>{/if}
    <button type="button" class="btn-ghost" disabled={busy} onclick={onclose}>Cancel</button>
    <button type="button" class="btn-primary" disabled={busy || !!problem} onclick={() => void run('save_benchmark_label', { id: candidate.id, label: $state.snapshot(label) })}>Save case</button>
  {/snippet}
</Dialog>

<style>
  .body { display: grid; gap: 16px; }
  h3, .field { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 500; margin: 0; }
  .text { color: var(--ink-strong); font-size: 13px; line-height: 1.5; margin: 5px 0 0; max-height: 150px; overflow-wrap: anywhere; overflow-y: auto; user-select: text; white-space: pre-wrap; }
  .field { display: grid; gap: 6px; }
  textarea { min-height: 96px; resize: vertical; }
  .choices { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 2px; }
  section .choices { margin-top: 8px; }
  .choice { background: none; border: 1px solid var(--line-strong); border-radius: var(--r-sm); color: var(--ink-soft); cursor: pointer; font: inherit; font-size: var(--fs-small); padding: 6px 12px; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out); }
  .choice:hover { background: var(--control-hover); }
  .choice[aria-pressed='true'] { background: var(--control-active); border-color: var(--ink-strong); color: var(--ink); font-weight: 600; }
  .choice:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .problem { color: var(--ink-mute); flex: 1 1 100%; font-size: var(--fs-small); margin: 0; }
</style>
