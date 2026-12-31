<script lang="ts">
  import { onMount } from 'svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Group from '../Group.svelte';
  import Row from '../Row.svelte';
  import Toggle from '../Toggle.svelte';
  import DictationArchive from './DictationArchive.svelte';
  import { hasNativePill } from '../../platform';
  import { appStore } from '../../stores';
  import { checkStatus } from '../../serviceStatus';
  import { ensureNotificationPermission } from '../../notifications';
  import { invoke } from '../../tauri';
  import { saveSetting, type ProviderId } from '../../settings';
  import { reinstallLatestUpdate } from '../../updateActions';
  import { MOTION_MS, motionMs, unfold } from '../../motion';

  const PROVIDERS: { value: ProviderId; label: string }[] = [
    { value: 'groq', label: 'Groq' }, { value: 'openai', label: 'OpenAI' },
    { value: 'google', label: 'Gemini' }, { value: 'assemblyai', label: 'AssemblyAI' },
    { value: 'openrouter', label: 'OpenRouter' }, { value: 'xai', label: 'xAI' },
  ];

  let verbose = $state(false);
  let ruin = $state(false);
  let devStartup = $state(false);
  let forceSetup = $state(false);
  let webPill = $state(false);
  let storageFull = $state(false);
  let provider = $state<ProviderId>('groq');
  let message = $state('');
  let statusRaw = $state('');

  async function setVerbose(value: boolean) {
    verbose = value;
    await invoke('set_dev_logging_enabled', { enabled: value }).catch(() => { verbose = !value; });
  }
  async function setRuin(value: boolean) {
    ruin = value; appStore.ruinAccessibility = value;
    if (value) appStore.devModeEnabled = true;
    await saveSetting('ruin_accessibility', value).catch(() => { ruin = !value; appStore.ruinAccessibility = !value; });
  }
  async function setDevStartup(value: boolean) {
    const previous = devStartup;
    devStartup = value; appStore.devModeOnStartup = value;
    await saveSetting('dev_mode_on_startup', value).catch(() => { devStartup = previous; appStore.devModeOnStartup = previous; });
  }
  async function setForceSetup(value: boolean) {
    forceSetup = value;
    await saveSetting('force_setup_on_launch', value).catch(() => { forceSetup = !value; });
  }
  async function setWebPill(value: boolean) {
    webPill = value;
    await saveSetting('web_pill', value).catch(() => { webPill = !value; });
  }
  function providerDown() {
    appStore.providerStatusSimulation = true;
    appStore.providerStatusAlerts = [{ providerId: provider, providerName: provider === 'google' ? 'Gemini' : provider, status: 'degraded', severity: 'high', message: 'Diagnostic provider degradation preview.', detailsUrl: '' }];
    message = `${PROVIDERS.find((p) => p.value === provider)?.label} now shows as down.`;
  }
  function offline() { appStore.isOnline = false; message = 'Verenu now looks offline.'; }
  function driveFull() { appStore.recoveryStorageWarning = true; message = 'The full drive notice is showing.'; }
  function globalMessage() { appStore.globalMessageSimulation = true; appStore.globalMessage = { message: 'Diagnostic global message preview.', showToUsers: true }; message = 'The announcement is showing.'; }
  const simulating = $derived(appStore.providerStatusSimulation || appStore.globalMessageSimulation || appStore.recoveryStorageWarning || !appStore.isOnline || storageFull);
  async function toggleStorage(enabled: boolean) {
    storageFull = enabled;
    await invoke('set_storage_full_simulation', { enabled }).catch(() => { storageFull = !enabled; });
    message = enabled ? 'Saving now fails.' : 'Saving works again.';
  }
  async function clearFaults() {
    appStore.providerStatusAlerts = []; appStore.providerStatusSimulation = false; appStore.globalMessage = null; appStore.globalMessageSimulation = false; appStore.recoveryStorageWarning = false; appStore.isOnline = true;
    await invoke('set_storage_full_simulation', { enabled: false }).catch(() => {});
    storageFull = false; message = 'Everything is back to normal.'; void checkStatus().catch(() => {});
  }
  async function notify(notificationType: 'service' | 'sync') {
    if (!(await ensureNotificationPermission())) { message = 'Notification permission not granted.'; return; }
    await invoke('test_notifications', { notificationType }).then(() => { message = 'Notification sent.'; }).catch((error) => { message = `Notification failed: ${String(error).slice(0, 100)}`; });
  }
  async function providerStatus() {
    statusRaw = '';
    await invoke('check_provider_status_raw').then((value) => { statusRaw = JSON.stringify(value, null, 2); }).catch((error) => { statusRaw = `Check failed: ${String(error).slice(0, 160)}`; });
  }

  onMount(() => {
    Promise.all([
      invoke<boolean>('get_dev_logging_enabled'), invoke<boolean | null>('get_setting', { key: 'ruin_accessibility' }),
      invoke<boolean | null>('get_setting', { key: 'dev_mode_on_startup' }),
      invoke<boolean | null>('get_setting', { key: 'force_setup_on_launch' }),
      invoke<boolean>('get_storage_full_simulation'),
      invoke<boolean | null>('get_setting', { key: 'web_pill' }),
    ]).then(([v, r, d, f, st, w]) => { verbose = v; ruin = r ?? false; devStartup = d ?? false; forceSetup = f ?? false; storageFull = st; webPill = w ?? false; }).catch(() => {});
  });
</script>

<div data-setting-target="developer-settings">
  <Group title="This app">
    <Row label="Verbose logging" description="Can include dictated text and prompts. Turn it off when you are done." target="developer-logs"><Toggle checked={verbose} onchange={setVerbose} label="Verbose logging" /></Row>
    <Row label="Dev mode on startup" description="Keep the Developer page after a restart." target="developer-dev-mode-startup"><Toggle checked={devStartup} onchange={setDevStartup} label="Enable dev mode on startup" /></Row>
    <Row label="Force setup on launch" description="Show setup every time, without erasing settings." target="developer-setup"><Toggle checked={forceSetup} onchange={setForceSetup} label="Force setup" /></Row>
    {#if hasNativePill}
      <Row label="Web pill" description="Shows the dictation pill as a web page, like before. That keeps a web renderer in memory." target="developer-web-pill"><Toggle checked={webPill} onchange={setWebPill} label="Web pill" /></Row>
    {/if}
    <Row label="Ruin accessibility" description="Puts a filtered dump of the app's state where screen readers read, so coding agents can see it. Screen readers become hard to use." target="developer-ruin-accessibility"><Toggle checked={ruin} onchange={setRuin} label="Ruin accessibility" /></Row>
  </Group>

  <DictationArchive />

  <Group title="Pretend something is wrong" description="Shows what people would see. Nothing real changes." target="developer-simulations">
    {#snippet actions()}{#if simulating}<button type="button" class="btn-ghost btn-compact" onclick={() => void clearFaults()}>Back to normal</button>{/if}{/snippet}
    <Row label="A provider is down" class="provider-down">
      <CompactSelect value={provider} options={PROVIDERS} label="Simulation provider" onchange={(value) => (provider = value)} width={120} openAbove />
      <button type="button" class="btn-ghost btn-compact" onclick={providerDown}>Show</button>
    </Row>
    <Row label="No internet"><button type="button" class="btn-ghost btn-compact" onclick={offline}>Show</button></Row>
    <Row label="An announcement"><button type="button" class="btn-ghost btn-compact" onclick={globalMessage}>Show</button></Row>
    <Row label="Drive is full" description="The notice only."><button type="button" class="btn-ghost btn-compact" onclick={driveFull}>Show</button></Row>
    <Row label="Saving fails" description="Every write to storage fails until you turn this off." target="developer-storage-simulation"><Toggle checked={storageFull} onchange={toggleStorage} label="Storage writes fail" /></Row>
    {#if message}<p class="message" role="status" transition:unfold={{ duration: motionMs(MOTION_MS.fast) }}>{message}</p>{/if}
  </Group>

  <Group title="Try the real thing">
    <Row label="System notification" description="Asks for permission the first time." target="developer-notifications"><button type="button" class="btn-ghost btn-compact" onclick={() => void notify('service')}>Send</button></Row>
    <Row label="Large sync notification" description="Click it to check that it opens Sync." target="developer-notifications-sync"><button type="button" class="btn-ghost btn-compact" onclick={() => void notify('sync')}>Send</button></Row>
    <Row label="Installer" description={appStore.updateReinstall.message || 'Downloads and installs the newest version again.'} target="developer-installer"><button type="button" class="btn-ghost btn-compact" disabled={appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging} onclick={() => void reinstallLatestUpdate(appStore.updateReinstall)}>Reinstall latest</button></Row>
    <Row label="Provider status" description="Shows the raw answer from the status service." target="developer-status">
      <button type="button" class="btn-ghost btn-compact" onclick={() => void providerStatus()}>Check providers</button>
      {#snippet below()}{#if statusRaw}<pre transition:unfold={{ duration: motionMs(MOTION_MS.fast) }}>{statusRaw}</pre>{/if}{/snippet}
    </Row>
  </Group>
  <p class="sr-only" role="status">{appStore.updateReinstall.message}</p>
</div>

<style>
  @container settings-panel (max-width: 320px) {
    :global(.provider-down) { grid-template-columns: minmax(0, 1fr); }
    :global(.provider-down .ui-row-control) { justify-content: flex-start; }
  }
  .message { border-top: 1px solid var(--line-soft); color: var(--ink-soft); font-size: 13px; line-height: 1.45; margin: 0; overflow-wrap: anywhere; padding: 11px var(--s-4); }
  pre { background: var(--paper-2); border-radius: var(--r-sm); color: var(--ink-soft); font-family: var(--mono); font-size: var(--fs-caption); line-height: 1.5; margin: 6px 0 4px; max-height: 200px; overflow: auto; overflow-wrap: anywhere; padding: 10px; user-select: text; white-space: pre-wrap; }
</style>
