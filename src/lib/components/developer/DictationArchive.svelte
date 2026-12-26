<script lang="ts">
  import { onMount } from 'svelte';
  import Callout from '../Callout.svelte';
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

<section class="archive" aria-label="Dictation archive" data-setting-target="developer-dictation-archive">
  <div class="setting-row">
    <div>
      <div class="label">Keep every dictation</div>
      <div class="desc">
        Records the transcript, the exact cleanup prompt and messages, model, settings, app, output, timings, and errors, including dictations that fail or are cancelled while processing.
        <strong>It ignores History retention{retention === 'Forever' ? '' : ` (${retention})`}: records stay until you delete them.</strong>
        They stay on this device and are left out of sync, backups, analytics, and diagnostics. API keys are never recorded. Backups you make of the whole computer can still copy them.
      </div>
    </div>
    <Toggle checked={enabled} onchange={(value) => void setEnabled(value)} disabled={!!busy} label="Keep every dictation" />
  </div>
  <div class="setting-row">
    <div>
      <div class="label">Keep the audio too</div>
      <div class="desc">Saves your voice as well, at about 2 MB per minute. {enabled ? '' : 'Turn on Keep every dictation first.'}</div>
    </div>
    <Toggle checked={enabled && audio} onchange={(value) => void setAudio(value)} disabled={!enabled || !!busy} label="Keep the audio too" />
  </div>
  <div class="setting-row usage">
    <div>
      <div class="label">Archive on this device</div>
      <div class="desc" aria-live="polite">{archiveSummary(status)}</div>
    </div>
    <div class="actions">
      <button class="btn-ghost btn-compact" disabled={!!busy || !enabled} onclick={() => void importHistory()}>{busy === 'import' ? 'Importing' : 'Import history'}</button>
      <button class="btn-ghost btn-compact" disabled={!!busy || !status?.records} onclick={() => void exportArchive()}>{busy === 'export' ? 'Exporting' : 'Export'}</button>
      <button bind:this={deleteButton} class="btn-danger btn-compact" disabled={!!busy || !status?.records} onclick={() => (confirmDelete = true)}>Delete</button>
    </div>
  </div>
  {#if message}<p class="msg" role="status">{message}</p>{/if}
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
  .desc strong { font-weight:600; color:var(--ink); }
  .actions { display:flex; flex-wrap:wrap; justify-content:flex-end; gap:8px; }
  .msg { margin:12px 0 0; font-size:12px; color:var(--ink-mute); overflow-wrap:anywhere; }
  .archive :global(.callout) { margin-top:12px; }
  @media (max-width: 760px) {
    .usage { flex-direction:column; align-items:stretch; }
    .actions { justify-content:flex-start; }
  }
</style>
