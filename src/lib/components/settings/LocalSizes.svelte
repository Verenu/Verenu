<script lang="ts">
  import { isAndroid } from '../../platform';
  import { tick } from 'svelte';
  import { localSttStore } from '../../localSttStore.svelte';
  import Callout from '../Callout.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import LocalDownloadProgress from './LocalDownloadProgress.svelte';
  import { ramNeededMb, type Hardware, type Preset, type RequiredLocalModel } from './modelPresets';
  import { modelDisplayLabel } from './models';
  import { phone } from '../../phone/phone.svelte';
  import { downloadMb, downloadPercent, isDownloading } from './presetDownload.svelte';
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
    inUse,
    asBackup,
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
    /** Dictation uses this model now, so its file stays when a size that shares it is deleted. */
    inUse: (model: RequiredLocalModel) => boolean;
    /** This model is what works offline. */
    asBackup: (model: RequiredLocalModel) => boolean;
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

  /** Its files are on their way, but something else was chosen since, so nothing switches to them. */
  const coming = (preset: Preset) => {
    const left = required(preset).filter(model => !has(model));
    return !pending(preset) && left.length > 0 && left.every(isDownloading);
  };
  const deletable = (preset: Preset) => required(preset).filter(model => !inUse(model));
  function deleteText(preset: Preset): string {
    const shared = required(preset).filter(inUse).map(model => modelDisplayLabel('local', model.id));
    return [
      shared.length ? `${shared.join(' and ')} stays, because dictation uses it.` : '',
      deletable(preset).some(asBackup) ? 'Keep working offline needs these files, so it stops.' : '',
      'You can download them again at any time. Your settings and history stay.',
    ].filter(Boolean).join(' ');
  }

  const canTest = (preset: Preset) => engineReady || !preset.target?.cleanupEnabled;

  const failure = (preset: Preset) => pending(preset) || coming(preset) ? undefined : required(preset)
    .map(model => model.task === 'transcription' ? localSttStore.downloadError[model.id] : undefined)
    .find(Boolean);
</script>

<ul bind:this={list} class="sizes" aria-label="Sizes for this device">
  {#each presets as preset, index (preset.id)}
    {@const active = preset.id === activeId}
    {@const missing = missingMb(preset)}
    {@const error = failure(preset)}
    {@const loading = pending(preset) || coming(preset)}
    {@const idle = !active && !missing && !loading && required(preset).length > 0}
    <li class="size" tabindex="-1">
      <div class="size-text">
        <span class="size-name">{preset.name}</span>
        <span class="size-desc">{blurb(preset)}</span>
        <span class="size-facts">
          {#if missing}{formatModelSize(loading ? downloadMb(preset) : missing)} download{:else if required(preset).length}Downloaded{:else}No download{/if}
          {#if required(preset).length} · Needs about {memoryGb(preset)} GB of memory{#if !hardware.unknown}, <span class="whole">you have {totalGb} GB</span>{/if}{/if}
        </span>
      </div>
      <div class="size-actions">
        {#if loading}
          <button type="button" class="btn-ghost btn-compact cancel" onclick={() => oncancel(preset)}>Cancel download</button>
        {:else}
          {#if active}<span class="ui-badge ui-badge--ok">In use</span>{/if}
          {#if idle && phone.on}
            {#if canTest(preset)}<button type="button" class="btn-quiet btn-compact" aria-label={`Test the speed of ${preset.name}`} disabled={testing} onclick={() => ontest(preset)}>Test speed</button>{/if}
            {#if deletable(preset).length}<button type="button" class="btn-quiet btn-compact" onclick={() => (deleting = preset)}>Delete files</button>{/if}
          {/if}
          {#if !active}
            <button type="button" class="btn-ghost btn-compact" aria-label={missing ? `Download and use ${preset.name}` : `Use local ${preset.name}`} disabled={pendingId !== null || presets.some(coming)} onclick={() => start(preset, index)}>{missing ? 'Download and use' : 'Use this'}</button>
          {/if}
        {/if}
      </div>
      {#if loading}
        <div class="size-wide"><LocalDownloadProgress percent={downloadPercent(preset)} label={pending(preset) ? 'Downloading. You can leave this page.' : 'Downloading, to use later.'} /></div>
      {/if}
      {#if error}<div class="size-wide"><Callout severity="error" compact>{error}</Callout></div>{/if}
      {#if (active && !missing && !loading) || (idle && !phone.on)}
        <div class="size-wide using">
          <span>{required(preset).map(model => modelDisplayLabel('local', model.id)).join(', then ')}</span>
          <span class="links">
            {#if canTest(preset)}<button type="button" class="ui-link" disabled={testing} aria-label={`Test the speed of ${preset.name}`} onclick={() => ontest(preset)}>Test speed</button>{/if}
            {#if idle && deletable(preset).length}<button type="button" class="ui-link" onclick={() => (deleting = preset)}>Delete files</button>{/if}
          </span>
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
    body={deleteText(preset)}
    confirmLabel="Delete files"
    danger
    oncancel={() => (deleting = null)}
    onconfirm={() => { ondelete(preset); deleting = null; }}
  />
{/if}

<style>
  .sizes { list-style: none; margin: 0; padding: 0; }
  .size { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 6px var(--s-4); padding: 12px 0; }
  .size:focus-visible { outline: 2px solid var(--focus); outline-offset: 5px; border-radius: var(--r-sm); }
  .size + .size { border-top: 1px solid var(--line-soft); }
  .size:last-child { padding-bottom: 0; }
  .size-text { display: grid; gap: 1px; min-width: 0; }
  .size-name { color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .size-desc { color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.45; }
  .size-facts, .using, .test-result { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; }
  .size-actions { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 6px; }
  .size-wide { grid-column: 1 / -1; }
  .using { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 4px 12px; }
  .links { display: flex; gap: 14px; }
  .whole { white-space: nowrap; }
  .test-result { margin: 0; }
  @container settings-panel (max-width: 480px) {
    .size { grid-template-columns: minmax(0, 1fr); }
    .size-actions { justify-content: flex-start; }
  }
</style>
