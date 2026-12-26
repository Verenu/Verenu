<script lang="ts">
  import { onMount } from 'svelte';
  import Callout from '../Callout.svelte';
  import Row from '../Row.svelte';
  import Toggle from '../Toggle.svelte';
  import IntegrationConfirmDialog from '../settings/IntegrationConfirmDialog.svelte';
  import { invoke } from '../../tauri';
  import { saveSetting } from '../../settings';
  import { archiveSummary, importMessage, type ArchiveImport, type ArchiveStatus } from '../../dictationArchive';

  let enabled = $state(false);
  let audio = $state(false);
  let retention = $state('30 days');
  let status = $state<ArchiveStatus | null>(null);
  let busy = $state('');
  let message = $state('');
  let failure = $state('');
  let confirmDelete = $state(false);
  let deleteButton: HTMLButtonElement | null = $state(null);

  async function refresh() {
    status = await invoke<ArchiveStatus>('get_dictation_archive_status');
  }

  async function run(name: string, action: () => Promise<string>) {
    busy = name;
    message = '';
    failure = '';
    try { message = await action(); }
    catch (error) { failure = String(error).slice(0, 200); }
    finally { busy = ''; }
    await refresh().catch(() => {});
  }

  const importHistory = () => run('import', async () =>
    importMessage(await invoke<ArchiveImport>('import_history_to_dictation_archive')));

  async function setEnabled(value: boolean) {
    const previous = enabled;
    enabled = value;
    message = '';
    failure = '';
    try { await saveSetting('dictation_archive_enabled', value); }
    catch (error) { enabled = previous; failure = String(error).slice(0, 200); return; }
    // History retention may remove these soon, so copy them as soon as the archive is on.
    if (value) await importHistory();
  }

  async function setAudio(value: boolean) {
    const previous = audio;
    audio = value;
    failure = '';
    await saveSetting('dictation_archive_audio_enabled', value).catch((error) => {
      audio = previous;
      failure = String(error).slice(0, 200);
    });
  }

  const exportArchive = () => run('export', async () =>
    `Saved to ${await invoke<string>('export_dictation_archive')}`);

  async function deleteArchive() {
    await run('delete', async () => {
      await invoke('delete_dictation_archive');
      return 'Archive deleted.';
    });
    confirmDelete = false;
  }

  onMount(() => {
    Promise.all([
      invoke<boolean | null>('get_setting', { key: 'dictation_archive_enabled' }),
      invoke<boolean | null>('get_setting', { key: 'dictation_archive_audio_enabled' }),
      invoke<string | null>('get_setting', { key: 'history_retention' }),
    ]).then(([on, withAudio, days]) => { enabled = on ?? false; audio = withAudio ?? false; retention = days ?? '30 days'; }).catch(() => {});
    const poll = () => { if (document.visibilityState === 'visible' && !busy) void refresh().catch(() => {}); };
    poll();
    const timer = setInterval(poll, 5000);
    return () => clearInterval(timer);
  });
</script>

<section class="ui-group archive" aria-label="Dictation archive" data-setting-target="developer-dictation-archive">
  <div class="ui-group-head"><h2 class="ui-group-title">Dictation archive</h2></div>
  <div class="ui-card">
    <Row label="Keep every dictation">
      <Toggle checked={enabled} onchange={(value) => void setEnabled(value)} disabled={!!busy} label="Keep every dictation" />
      {#snippet below()}
        <p class="about">Records the transcript, the exact cleanup prompt, settings, result, timing, and errors, also for dictations that fail. <strong>It ignores History retention{retention === 'Forever' ? '' : ` (${retention})`}: records stay until you delete them.</strong></p>
        <p class="about">Everything stays on this device and is left out of sync, backups, analytics, and diagnostics. API keys are never recorded. Backups of the whole computer can still copy it.</p>
      {/snippet}
    </Row>
    <Row label="Keep the audio too" description="Saves your voice as well, about 2 MB per minute.{enabled ? '' : ' Turn on Keep every dictation first.'}">
      <Toggle checked={enabled && audio} onchange={(value) => void setAudio(value)} disabled={!enabled || !!busy} label="Keep the audio too" />
    </Row>
    <Row label="Archive on this device">
      {#snippet below()}
        <p class="about" aria-live="polite">{archiveSummary(status)}</p>
        <div class="actions">
          <button type="button" class="btn-ghost btn-compact" disabled={!!busy || !enabled} onclick={() => void importHistory()}>{busy === 'import' ? 'Importing' : 'Import history'}</button>
          <button type="button" class="btn-ghost btn-compact" disabled={!!busy || !status?.records} onclick={() => void exportArchive()}>{busy === 'export' ? 'Exporting' : 'Export'}</button>
          <button type="button" bind:this={deleteButton} class="btn-danger btn-compact" disabled={!!busy || !status?.records} onclick={() => (confirmDelete = true)}>Delete</button>
        </div>
      {/snippet}
    </Row>
  </div>
  {#if message}<p class="message" role="status">{message}</p>{/if}
  {#if failure}<Callout severity="error" title="That did not work" compact>{failure}</Callout>{/if}
  {#if status?.last_error}<Callout severity="warning" title="A dictation is missing from the archive" compact>{status.last_error}</Callout>{/if}
</section>

{#if confirmDelete}
  <IntegrationConfirmDialog
    title="Delete the archive?"
    body={`This permanently deletes ${archiveSummary(status)}. Your dictation history is not affected.`}
    confirmLabel="Delete archive"
    busy={busy === 'delete'}
    oncancel={() => (confirmDelete = false)}
    onconfirm={() => void deleteArchive()}
    restoreFocus={() => deleteButton}
  />
{/if}

<style>
  .about { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; margin: 0 0 6px; max-width: 72ch; }
  .about strong { color: var(--ink-strong); font-weight: 600; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; padding: 6px 0 4px; }
  .message { color: var(--ink-mute); font-size: var(--fs-small); margin: 10px 2px 0; overflow-wrap: anywhere; }
  .archive :global(.callout) { margin-top: 12px; }
</style>
