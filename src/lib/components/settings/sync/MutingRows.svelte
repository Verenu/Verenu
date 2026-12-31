<script lang="ts">
  import { LET_OTHERS_MUTE_LABEL, MUTE_OTHERS_LABEL, letOthersMute, muteOthers } from '../../../syncMutingSetting.svelte';
  import Row from '../../Row.svelte';
  import Toggle from '../../Toggle.svelte';

  /** Settings search only leads to the rows on the Sync page. */
  let { findable = true }: { findable?: boolean } = $props();

  const rows = [
    { setting: muteOthers, label: MUTE_OTHERS_LABEL, target: 'sync-muting' },
    { setting: letOthersMute, label: LET_OTHERS_MUTE_LABEL, target: 'sync-mute-allowed' },
  ];
</script>

{#each rows as { setting, label, target } (target)}
  <Row {label} target={findable ? target : undefined}>
    <Toggle checked={setting.enabled} onchange={(value) => setting.setEnabled(value)} disabled={setting.disabled} {label} bind:error={setting.flashError} />
    {#snippet below()}
      {#if setting.loadFailed}
        <div class="failed" role="alert">Could not load this setting. <button type="button" class="ui-link" onclick={() => setting.load()}>Try again</button></div>
      {:else if setting.saveFailed}
        <div class="failed" role="alert">Could not save this setting. Try again.</div>
      {/if}
    {/snippet}
  </Row>
{/each}

<style>
  .failed { color: var(--danger); font-size: var(--fs-small); }
</style>
