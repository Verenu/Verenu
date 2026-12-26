<script lang="ts">
  import { isAndroid } from '../../platform';
  import Group from '../Group.svelte';
  import AppAccess from './AppAccess.svelte';
  import BrowserApps from './BrowserApps.svelte';
  import GithubIntegration from './GithubIntegration.svelte';
  import T3Integration from './T3Integration.svelte';
</script>

<h2 class="settings-h">Integrations</h2>

<Group title="Tools">
  <T3Integration />
  <GithubIntegration />
</Group>

<!-- Never put this behind the terms: removing access must always work. -->
<Group title="Apps that can use dictation" target="app-access">
  <AppAccess />
  {#if !isAndroid}<BrowserApps />{/if}
</Group>
