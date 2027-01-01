<script lang="ts">
  import { onMount } from 'svelte';
  import { extensionAccess, lastUsedText, type AccessGrant, type BrowserApps } from '../../appAccess';
  import { openExternal } from '../../openExternal';
  import Icon from '../Icon.svelte';
  import IntegrationRow, { type IntegrationState } from './IntegrationRow.svelte';

  /** Both are loaded by the rows below, so this one changes with them. */
  let { browserApps, grants }: { browserApps: BrowserApps | null; grants: AccessGrant[] | null } = $props();

  let now = $state(Date.now());
  onMount(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  /** The extension connects only while it dictates, and can disconnect while Verenu is closed. So this says what Verenu allows. */
  const status = $derived.by((): IntegrationState | null => {
    if (!browserApps || !grants) return null;
    const { added, allowed, lastUsedAt } = extensionAccess(browserApps, grants);
    if (allowed) return { tone: added ? 'ok' : 'warn', text: added ? 'Has access' : 'Has access, but is not set up in a browser', meta: [lastUsedText(lastUsedAt, now)] };
    return { tone: 'off', text: added ? 'Added, not connected yet' : 'Not connected' };
  });
</script>

<IntegrationRow name="Verenu for Browsers" label="Verenu for Browsers" purpose="Dictate with a website's own microphone button. Beta, not in the Chrome Web Store yet." target="browser-extension" {status}>
  {#snippet icon()}<Icon name="puzzle" size={22} stroke={1.6} />{/snippet}
  {#snippet action()}<button type="button" class="btn-ghost btn-compact" onclick={() => void openExternal('https://github.com/Verenu/verenu-browser#install')}>Install guide<Icon name="external" size={13} /></button>{/snippet}
</IntegrationRow>
