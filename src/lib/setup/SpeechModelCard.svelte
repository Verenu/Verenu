<script lang="ts">
  import Callout from '../components/Callout.svelte';
  import { cancelLocalModelDownload, downloadLocalModel, localSttStore } from '../localSttStore.svelte';

  let { modelId }: { modelId: string } = $props();

  const model = $derived(localSttStore.models.find((item) => item.id === modelId));
  const ready = $derived(model?.is_downloaded === true || model?.install_kind === 'system_managed');
  const downloading = $derived(
    !ready && (localSttStore.state.downloading_model_id === modelId || model?.is_downloading === true),
  );
  const progress = $derived(localSttStore.downloadProgress[modelId]?.progress ?? 0);
  const percent = $derived(Math.round(progress * 100));
  const stage = $derived(localSttStore.downloadStage[modelId] ?? 'downloading');
  const stageLabel = $derived(stage === 'verifying' ? 'Checking the download' : stage === 'extracting' ? 'Installing' : 'Downloading');
  const error = $derived(localSttStore.downloadError[modelId]);
  const languages = $derived(model?.supported_languages?.length ?? 0);
</script>

<div class="speech-model">
  <div class="speech-model-card" class:is-ready={ready}>
    <div class="speech-model-copy">
      <strong>{model?.name ?? 'Speech model'}</strong>
      <p>{languages > 1 ? `Understands ${languages} languages` : 'Turns your speech into text'}{model?.size_mb ? ` · about ${model.size_mb} MB` : ''}</p>
    </div>
    {#if ready}
      <div class="speech-model-ready" role="status">
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m5 12 4 4L19 6"/></svg>
        Ready
      </div>
    {:else if downloading}
      <button class="btn-ghost btn-compact" type="button" onclick={() => cancelLocalModelDownload(modelId)}>Cancel download</button>
    {:else if !error}
      <button class="btn-primary btn-compact" type="button" onclick={() => downloadLocalModel(modelId)}>Download model</button>
    {/if}
  </div>

  {#if downloading}
    <div class="speech-model-progress">
      <div class="speech-model-progress-row">
        <span role="status">{stageLabel}</span>
        <span>{percent}%</span>
      </div>
      <div
        class="speech-model-track"
        role="progressbar"
        aria-label="Speech model download"
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={percent}
      ><span style={`width: ${Math.max(4, percent)}%`}></span></div>
    </div>
  {:else if error && !ready}
    <Callout
      severity="error"
      title="The speech model did not download"
      action={{ label: 'Retry download', onclick: () => downloadLocalModel(modelId) }}
    >{error}</Callout>
  {/if}
</div>

<style>
  .speech-model { display: flex; flex-direction: column; gap: 12px; }

  .speech-model-card {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 15px;
    border: 1px solid var(--line-strong);
    border-radius: var(--setup-card-radius);
    background: var(--bg-elev);
  }
  .speech-model-card.is-ready { border-color: var(--success-line); background: var(--success-bg); }

  .speech-model-copy { min-width: 0; flex: 1; display: flex; flex-direction: column; gap: 3px; text-align: left; }
  .speech-model-copy strong { color: var(--ink-strong); font-size: 14px; font-weight: 500; }
  .speech-model-copy p { margin: 0; color: var(--ink-mute); font-size: 12.5px; line-height: 1.45; }

  .speech-model-card button { flex-shrink: 0; }

  .speech-model-ready {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--success);
    font-size: 12.5px;
    font-weight: 600;
  }

  .speech-model-progress { display: flex; flex-direction: column; gap: 6px; }
  .speech-model-progress-row {
    display: flex;
    justify-content: space-between;
    color: var(--ink-mute);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .speech-model-track { height: 5px; overflow: hidden; border-radius: 999px; background: var(--line); }
  .speech-model-track span {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 180ms ease;
  }

  @media (prefers-reduced-motion: reduce) {
    .speech-model-track span { transition: none; }
  }
</style>
