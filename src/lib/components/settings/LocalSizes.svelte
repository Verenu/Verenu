<script lang="ts">
  import { isAndroid } from '../../platform';
  import { tick } from 'svelte';
  import { localLlmStore } from '../../localLlmStore.svelte';
  import { localSttStore } from '../../localSttStore.svelte';
  import Callout from '../Callout.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import LocalDownloadProgress from './LocalDownloadProgress.svelte';
  import { ramNeededMb, type Hardware, type Preset, type RequiredLocalModel } from './modelPresets';
  import { modelDisplayLabel } from './models';
  import { formatModelSize } from './providerFacts';

  /** The on-device sizes: how big, how much memory, and one button each. */
  let {
    presets,
    activeId,
    hardware,
    installed,
    pendingId,
    testing,
    test,
    engineReady,
    onuse,
    oncancel,
    ondelete,
    ontest,
  }: {
    presets: Preset[];
    activeId: string | null;
    hardware: Hardware;
    installed: { transcription: string[]; cleanup: string[] };
    pendingId: string | null;
    testing: boolean;
    test: { id: string; text: string } | null;
    /** Cleanup models need a small engine besides their own file. */
    engineReady: boolean;
    onuse: (preset: Preset) => void;
    oncancel: (preset: Preset) => void;
    ondelete: (preset: Preset) => void;
    ontest: (preset: Preset) => void;
  } = $props();

  let deleting = $state<Preset | null>(null);
  let list = $state<HTMLElement | null>(null);

  /** The button turns into Cancel once a download starts, so the keyboard follows it there. */
  async function start(preset: Preset, index: number) {
    onuse(preset);
    await tick();
    list?.children[index]?.querySelector<HTMLElement>('.cancel')?.focus({ preventScroll: true });
  }

  // When a download ends, its Cancel button goes away. Keep the keyboard on the size it was for.
  let lastPending: string | null = null;
  $effect(() => {
    const ended = lastPending && !pendingId ? presets.findIndex(preset => preset.id === lastPending) : -1;
    lastPending = pendingId;
    if (ended < 0) return;
    void tick().then(() => {
      if (!document.activeElement || document.activeElement === document.body) (list?.children[ended] as HTMLElement | undefined)?.focus({ preventScroll: true });
    });
  });

  const BLURB: Record<string, string> = {
    fastest: `Quick, and light on memory. Good for most ${isAndroid ? 'phones' : 'computers'}.`,
    balanced: 'Tidier wording and punctuation. A little slower.',
    accurate: `The most accurate. Slower, and wants a strong ${isAndroid ? 'phone' : 'computer'}.`,
    only: 'Writes down what you say, with no cleanup.',
  };
  const blurb = (preset: Preset) => BLURB[preset.id.slice(preset.id.lastIndexOf('-') + 1)] ?? preset.tagline;

  const required = (preset: Preset) => preset.target?.requiredLocalModels ?? [];
  const has = (model: RequiredLocalModel) => installed[model.task].includes(model.id);
  const missingMb = (preset: Preset) => required(preset).filter(model => !has(model)).reduce((sum, model) => sum + model.sizeMb, 0);
  const memoryGb = (preset: Preset) => Math.ceil(ramNeededMb(required(preset).map(model => model.sizeMb)) / 1024);
  const totalGb = $derived(Math.round(hardware.totalRamMb / 1024));
  const pending = (preset: Preset) => pendingId === preset.id || pendingId === `fallback-${preset.id}`;

  /** One bar for every file of a size, weighted by how large each file is. */
  function percent(preset: Preset): number {
    const models = required(preset);
    const total = models.reduce((sum, model) => sum + model.sizeMb, 0);
    const done = models.reduce((sum, model) => {
      const progress = (model.task === 'transcription' ? localSttStore : localLlmStore).downloadProgress[model.id]?.progress ?? 0;
      return sum + model.sizeMb * (has(model) ? 1 : progress);
    }, 0);
    return total ? (done / total) * 100 : 0;
  }

  const canTest = (preset: Preset) => engineReady || !preset.target?.cleanupEnabled;

  const failure = (preset: Preset) => pending(preset) ? undefined : required(preset)
    .map(model => model.task === 'transcription' ? localSttStore.downloadError[model.id] : undefined)
    .find(Boolean);
</script>

<ul bind:this={list} class="sizes" aria-label="Sizes for this device">
  {#each presets as preset, index (preset.id)}
    {@const active = preset.id === activeId}
    {@const missing = missingMb(preset)}
    {@const error = failure(preset)}
    <li class="size" tabindex="-1">
      <div class="size-text">
        <span class="size-name">{preset.name}</span>
        <span class="size-desc">{blurb(preset)}</span>
        <span class="size-facts">
          {#if missing}{formatModelSize(missing)} download{:else if required(preset).length}Downloaded{:else}No download{/if}
          {#if required(preset).length} · Needs about {memoryGb(preset)} GB of memory{#if !hardware.unknown}, you have {totalGb} GB{/if}{/if}
        </span>
      </div>
      <div class="size-actions">
        {#if pending(preset)}
          <button type="button" class="btn-ghost btn-compact cancel" onclick={() => oncancel(preset)}>Cancel download</button>
        {:else}
          {#if active}<span class="ui-badge ui-badge--ok">In use</span>{/if}
          {#if !active && !missing && required(preset).length}
            {#if canTest(preset)}<button type="button" class="btn-quiet btn-compact" aria-label={`Test the speed of ${preset.name}`} disabled={testing} onclick={() => ontest(preset)}>Test speed</button>{/if}
            <button type="button" class="btn-quiet btn-compact" onclick={() => (deleting = preset)}>Delete files</button>
          {/if}
          {#if !active}
            <button type="button" class="btn-ghost btn-compact" aria-label={missing ? `Download and use ${preset.name}` : `Use local ${preset.name}`} disabled={pendingId !== null} onclick={() => start(preset, index)}>{missing ? 'Download and use' : 'Use this'}</button>
          {/if}
        {/if}
      </div>
      {#if pending(preset)}
        <div class="size-wide"><LocalDownloadProgress percent={percent(preset)} label="Downloading. You can leave this page." /></div>
      {/if}
      {#if error}<div class="size-wide"><Callout severity="error" compact>{error}</Callout></div>{/if}
      {#if active && !missing}
        <div class="size-wide using">
          <span>{required(preset).map(model => modelDisplayLabel('local', model.id)).join(', then ')}</span>
          {#if canTest(preset)}<button type="button" class="ui-link" disabled={testing} aria-label={`Test the speed of ${preset.name}`} onclick={() => ontest(preset)}>Test speed</button>{/if}
        </div>
      {/if}
      {#if test?.id === preset.id}<p class="size-wide test-result" role="status">{test.text}</p>{/if}
    </li>
  {/each}
</ul>

{#if deleting}
  {@const preset = deleting}
  <ConfirmDialog
    title={`Delete the ${preset.name} files?`}
    body={preset.id === activeId
      ? 'Dictation uses them now, so it stops working until you choose something else or download them again. Your settings and history stay.'
      : 'This frees up space. You can download them again at any time. Your settings and history stay.'}
    confirmLabel="Delete files"
    danger
    oncancel={() => (deleting = null)}
    onconfirm={() => { deleting = null; ondelete(preset); }}
  />
{/if}

<style>
  .sizes { list-style: none; margin: 0; padding: 0; }
  .size { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 6px var(--s-4); padding: 12px 0; }
  .size:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; border-radius: var(--r-sm); }
  .size + .size { border-top: 1px solid var(--line-soft); }
  .size:last-child { padding-bottom: 0; }
  .size-text { display: grid; gap: 1px; min-width: 0; }
  .size-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .size-desc { color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.45; }
  .size-facts, .using, .test-result { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .size-actions { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 6px; }
  .size-wide { grid-column: 1 / -1; }
  .using { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 4px 12px; }
  .test-result { margin: 0; }
  @container settings-panel (max-width: 480px) {
    .size { grid-template-columns: minmax(0, 1fr); }
    .size-actions { justify-content: flex-start; }
  }
</style>
