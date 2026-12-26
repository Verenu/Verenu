<script lang="ts">
  import type { UpdateInfo } from '../../stores';
  import { appStore } from '../../stores';
  import { icons } from '../../icons';
  import Callout from '../../components/Callout.svelte';
  import { installActionLabel } from './helpers';

  let { currentVersion, updateInfo, installing, onInstall, onDismiss }: {
    currentVersion: string;
    updateInfo: UpdateInfo;
    installing: boolean;
    onInstall: () => void;
    onDismiss: () => void;
  } = $props();

  const icon = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">${icons.download}</svg>`;
  const actionLabel = $derived(
    appStore.updateInstalled ? 'Installed'
    : installing ? (updateInfo.installMode === 'download' ? 'Opening…' : 'Installing…')
    : installActionLabel(updateInfo)
  );
</script>

<Callout
  severity="info"
  iconHtml={icon}
  class="update-banner"
  title={appStore.updateInstalled ? '' : `Verenu ${updateInfo.version} is available`}
  action={{ label: actionLabel, onclick: onInstall, disabled: installing || appStore.updateInstalled || appStore.updateChannelChanging }}
  onDismiss={installing || appStore.updateInstalled ? undefined : onDismiss}
>
  {#if appStore.updateInstalled}
    {appStore.updateProgress || 'Update installed. Quit and reopen Verenu to finish.'}
  {:else}
    <p>{appStore.updateProgress || updateInfo.installHint || `You have ${currentVersion}.`}</p>
    {#if appStore.updateInstallError}<p>{appStore.updateInstallError}</p>{/if}
  {/if}
</Callout>
