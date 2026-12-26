<script lang="ts">
  import { invoke } from '../../tauri';
  import MacPermissions from '../MacPermissions.svelte';
  import AndroidPermissions from '../AndroidPermissions.svelte';
  import { isAndroid } from '../../platform';
  import type { ProviderId } from '../../settings';

  let provider = $state<ProviderId | null>(null);

  invoke<string | null>('get_setting', { key: 'transcription_provider' })
    .then((p) => { if (p) provider = p as ProviderId; })
    .catch(() => {});
</script>

<h2 class="settings-h">Permissions</h2>
{#if isAndroid}
  <p class="panel-note">
    An app update can switch the Accessibility Service off, which hides the dictation pill.
  </p>

  <div data-setting-target="permissions">
    <AndroidPermissions />
  </div>
{:else}
  <div data-setting-target="permissions">
    <MacPermissions variant="settings" {provider} />
  </div>
{/if}

<style>
  h2 { margin-bottom: 6px; }
</style>
