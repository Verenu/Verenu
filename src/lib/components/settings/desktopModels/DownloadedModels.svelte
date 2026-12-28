<script lang="ts">
  import { localLlmStore, deleteLocalLlmRuntime } from '../../../localLlmStore.svelte';
  import { downloadLocalModel, cancelLocalModelDownload, deleteLocalModel, localSttStore, openLocalModelsFolder } from '../../../localSttStore.svelte';
  import Dialog from '../../Dialog.svelte';
  import Icon from '../../Icon.svelte';
  import ConfirmDialog from '../ConfirmDialog.svelte';
  import { formatModelSize } from '../providerFacts';
  import { STEP_NAME, type ModelSettings } from './modelSettings.svelte';
  import { STEPS } from './picker';

  /** Every file the models on this computer take up, with a way to delete each one. */
  let { page, onclose }: { page: ModelSettings; onclose: () => void } = $props();

  type File = { key: string; label: string; kind: string; sizeMb: number; inUse: boolean; remove: () => Promise<unknown> };
  const files = $derived<File[]>([
    ...STEPS.flatMap(step => page.localOptions(step).filter(model => model.here && !model.system).map(model => ({
      key: `${step}/${model.id}`, label: model.label, kind: STEP_NAME[step], sizeMb: model.sizeMb,
      inUse: page.isOn(step) && page.localModel(step) === model.id, remove: () => page.deleteLocal(step, model.id),
    }))),
    ...(localLlmStore.runtime?.installed ? [{
      key: 'engine', label: 'Cleanup engine', kind: 'Runs cleanup models', sizeMb: localLlmStore.runtime.approx_download_mb ?? 0,
      inUse: page.isOn('cleanup') && !!page.localModel('cleanup')?.startsWith('local/'), remove: deleteLocalLlmRuntime,
    }] : []),
  ]);
  /** An extra for the speech models of macOS, which learns the words in your vocabulary. */
  const booster = $derived(localSttStore.models.find(model => model.engine_type === 'ctc_booster'));
  const boosterPercent = $derived(Math.round((localSttStore.downloadProgress[booster?.id ?? '']?.progress ?? 0) * 100));

  let asking = $state.raw<File | null>(null);
  let problem = $state('');
  async function remove(file: File) {
    asking = null;
    problem = '';
    try { await file.remove(); } catch (error) {
      console.error('delete local model failed', error);
      problem = `Could not delete ${file.label}. Try again.`;
    }
  }
</script>

{#snippet footer()}
  <button type="button" class="btn-ghost" onclick={() => void openLocalModelsFolder()}>Open folder</button>
{/snippet}

<Dialog title="Downloaded models" width={420} {footer} {onclose}>
  <ul class="files">
    {#each files as file (file.key)}
      <li>
        <span class="name">{file.label}</span>
        <span class="end">{file.kind}{file.sizeMb ? `, ${formatModelSize(file.sizeMb)}` : ''}</span>
        <button type="button" class="icon-btn" aria-label="Delete {file.label}" onclick={() => (asking = file)}><Icon name="trash" size={15} /></button>
      </li>
    {:else}<li class="end">Nothing is downloaded.</li>{/each}
    {#if booster && !booster.is_downloaded}
      <li>
        <span class="name" title={booster.description}>{booster.name}</span>
        {#if booster.is_downloading}
          <span class="end">{boosterPercent}%</span>
          <button type="button" class="btn-ghost btn-compact" onclick={() => void cancelLocalModelDownload(booster.id)}>Stop</button>
        {:else}
          <span class="end">{formatModelSize(booster.size_mb)}</span>
          <button type="button" class="btn-ghost btn-compact" onclick={() => void downloadLocalModel(booster.id)}>Download</button>
        {/if}
      </li>
    {:else if booster}
      <li>
        <span class="name" title={booster.description}>{booster.name}</span>
        <span class="end">{formatModelSize(booster.size_mb)}</span>
        <button type="button" class="icon-btn" aria-label="Delete {booster.name}" onclick={() => (asking = { key: booster.id, label: booster.name, kind: '', sizeMb: 0, inUse: false, remove: () => deleteLocalModel(booster.id) })}><Icon name="trash" size={15} /></button>
      </li>
    {/if}
  </ul>
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
</Dialog>

{#if asking}
  {@const file = asking}
  <ConfirmDialog
    title="Delete {file.label}?"
    body={file.inUse ? 'It is in use now. You can download it again at any time.' : 'You can download it again at any time.'}
    confirmLabel="Delete"
    danger
    oncancel={() => (asking = null)}
    onconfirm={() => void remove(file)}
  />
{/if}

<style>
  .files { margin: 0; padding: 0; list-style: none; }
  .files li { display: flex; align-items: center; gap: 10px; min-height: 40px; padding: 4px 0; }
  .files li + li { border-top: 1px solid var(--line-soft); }
  .name { flex: 1; min-width: 0; overflow: hidden; color: var(--ink); font-size: var(--fs-body); font-weight: 500; text-overflow: ellipsis; white-space: nowrap; }
  .end { flex: none; color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .problem { margin: 8px 0 0; color: var(--danger); font-size: var(--fs-small); }
</style>
