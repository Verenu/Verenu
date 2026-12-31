<script lang="ts">
  import { isAndroid, isMac } from '../../../platform';
  import { LET_OTHERS_MUTE_LABEL, MUTE_OTHERS_LABEL, PAUSE_MEDIA_LABEL, letOthersMute, muteOthers, pauseMedia, type SyncMutingSetting } from '../../../syncMutingSetting.svelte';
  import CompactSelect from '../../CompactSelect.svelte';
  import Row from '../../Row.svelte';
  import Toggle from '../../Toggle.svelte';

  /** The message after pairing has only the two switches, and settings search never leads there. */
  let { page = true }: { page?: boolean } = $props();

  const macHelp = 'macOS does not let Verenu pause other apps, so your other devices can only mute this Mac.';
  const pauseHelp = `Music and videos wait until your other device is done. Verenu resumes only what it paused itself. ${isAndroid ? 'What cannot be paused, such as a game, is muted. Calls are never paused and keep their sound.' : 'What cannot be paused, such as a game or a call, is muted.'}`;

  const rows = [
    { setting: muteOthers, label: MUTE_OTHERS_LABEL, target: 'sync-muting', help: '' },
    { setting: letOthersMute, label: LET_OTHERS_MUTE_LABEL, target: 'sync-mute-allowed', help: isMac ? macHelp : '' },
  ];
</script>

{#snippet problem(setting: SyncMutingSetting)}
  {#if setting.loadFailed}
    <div class="failed" role="alert">Could not load this setting. <button type="button" class="ui-link" onclick={() => setting.load()}>Try again</button></div>
  {:else if setting.saveFailed}
    <div class="failed" role="alert">Could not save this setting. Try again.</div>
  {/if}
{/snippet}

{#each rows as { setting, label, target, help } (target)}
  <Row {label} {help} target={page ? target : undefined}>
    <Toggle checked={setting.enabled} onchange={(value) => setting.setEnabled(value)} disabled={setting.disabled} {label} bind:error={setting.flashError} />
    {#snippet below()}{@render problem(setting)}{/snippet}
  </Row>
{/each}
{#if page && !isMac}
  <Row label={PAUSE_MEDIA_LABEL} help={pauseHelp} target="sync-pause-media">
    {#if pauseMedia.loaded}
      <CompactSelect
        value={pauseMedia.enabled ? 'pause' : 'mute'}
        options={[{ value: 'pause', label: 'Pause media' }, { value: 'mute', label: 'Only mute' }]}
        label={PAUSE_MEDIA_LABEL}
        onchange={(value) => pauseMedia.setEnabled(value === 'pause')}
      />
    {/if}
    {#snippet below()}{@render problem(pauseMedia)}{/snippet}
  </Row>
{/if}

<style>
  .failed { color: var(--danger); font-size: var(--fs-small); }
</style>
