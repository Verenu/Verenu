<script lang="ts">
  import { extensionAccess, lastUsedText, type AccessGrant, type BrowserApps } from '../../appAccess';
  import { openExternal } from '../../openExternal';
  import Icon from '../Icon.svelte';
  import IntegrationRow, { type IntegrationState } from './IntegrationRow.svelte';

  /** Both are loaded by the rows below, so this one changes with them. */
  let { browserApps, grants }: { browserApps: BrowserApps | null; grants: AccessGrant[] | null } = $props();

  const status = $derived.by((): IntegrationState | null => {
    if (!browserApps || !grants) return null;
    const { added, grant } = extensionAccess(browserApps, grants);
    if (grant) return { tone: 'ok', text: 'Connected', meta: [lastUsedText(grant.last_used_at, Date.now())] };
    return { tone: 'off', text: added ? 'Added, not connected yet' : 'Not connected' };
  });
</script>

<IntegrationRow name="Verenu for Browsers" label="Verenu for Browsers" purpose="Dictate with a website's own microphone button. Beta, not in the Chrome Web Store yet." target="browser-extension" {status}>
  {#snippet icon()}<Icon name="puzzle" size={22} stroke={1.6} />{/snippet}
  {#snippet action()}<button type="button" class="btn-ghost btn-compact" onclick={() => void openExternal('https://github.com/Verenu/verenu-browser#install')}>Install guide<Icon name="external" size={13} /></button>{/snippet}
</IntegrationRow>
