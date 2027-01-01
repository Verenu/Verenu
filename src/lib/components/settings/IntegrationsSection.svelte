<script lang="ts">
  import type { AccessGrant, BrowserApps as BrowserAppsState } from '../../appAccess';
  import { isAndroid } from '../../platform';
  import Group from '../Group.svelte';
  import AgentSetup from './AgentSetup.svelte';
  import AppAccess from './AppAccess.svelte';
  import BrowserApps from './BrowserApps.svelte';
  import BrowserExtension from './BrowserExtension.svelte';
  import GithubIntegration from './GithubIntegration.svelte';
  import T3Integration from './T3Integration.svelte';

  let grants = $state<AccessGrant[] | null>(null);
  let browserApps = $state<BrowserAppsState | null>(null);
</script>

<h2 class="settings-h">Integrations</h2>

<Group title="Tools">
  {#if !isAndroid}
    <AgentSetup />
    <BrowserExtension {browserApps} {grants} />
  {/if}
  <T3Integration />
  <GithubIntegration />
</Group>

<!-- Never put this behind the terms: removing access must always work. -->
<Group title="Apps that can use dictation" target="app-access">
  <AppAccess bind:known={grants} />
  {#if !isAndroid}<BrowserApps bind:current={browserApps} />{/if}
</Group>
