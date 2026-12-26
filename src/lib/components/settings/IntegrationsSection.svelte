<script lang="ts">
  import Group from '../Group.svelte';
  import GithubIntegration from './GithubIntegration.svelte';
  import T3Integration from './T3Integration.svelte';
</script>

<h2 class="settings-h">Integrations</h2>
<p class="settings-lede">Connect Verenu to the other tools you use.</p>

<Group title="Tools">
  <T3Integration />
  <GithubIntegration />
</Group>
