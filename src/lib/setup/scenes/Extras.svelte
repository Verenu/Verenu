<script lang="ts">
  import { onMount } from 'svelte';
  import { appStore } from '../../stores';
  import { loadSettingsSnapshot, saveSetting } from '../../settings';
  import { DEFAULT_SEND_PHRASE } from '../../sendPhrase';
  import { openSetupSettings } from '../../settingsNavigation';
  import { formatIpcError } from '../../errors';
  import { listenForSyncCompletion } from '../../syncStore.svelte';

  /** Two things a computer can do that nobody would look for. Phones have neither. `sends` is for when dictation works. */
  let { sends = true }: { sends?: boolean } = $props();
  let phrase = $state(DEFAULT_SEND_PHRASE);
  let on = $state(false);
  let error = $state('');
  let reads = 0;

  function read() {
    const mine = ++reads;
    void loadSettingsSnapshot().then((saved) => {
      if (mine !== reads) return;
      phrase = saved.send_phrase || DEFAULT_SEND_PHRASE;
      on = saved.send_phrase_enabled === true;
    }).catch(() => { /* The defaults are what a new user has. */ });
  }

  // Both can change in Settings, or on a device that was just paired.
  $effect(() => {
    void appStore.settingsOpen;
    read();
  });
  onMount(() => {
    const heard = listenForSyncCompletion(read);
    return () => { void heard.then((stop) => stop()); };
  });

  async function turnOn() {
    error = '';
    try {
      await saveSetting('send_phrase_enabled', true);
      reads++; // what was asked before this is out of date
      on = true;
    } catch (err) {
      error = formatIpcError(err, 'Could not turn this on');
    }
  }
</script>

<ul data-testid="setup-extras">
  {#if sends}<li>End with "{phrase}" and Verenu presses Enter once it sees your text arrive. {#if on}It is on.{:else}<button class="ui-link" onclick={turnOn}>Turn it on</button>{/if}</li>{/if}
  <li>Set up your AI agent or the browser extension in <button class="ui-link" onclick={() => openSetupSettings('integrations')}>Integrations</button>.</li>
</ul>
{#if error}<p class="note bad" role="alert">{error}</p>{/if}

<style>
  ul { display: grid; gap: 6px; margin: 24px 0 0; padding: 16px 0 0; border-top: 1px solid var(--line); list-style: none; color: var(--ink-mute); font-size: 14px; line-height: 1.5; }
</style>
