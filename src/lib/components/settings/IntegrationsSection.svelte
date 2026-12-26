<script lang="ts">
  import Group from '../Group.svelte';
  import GithubIntegration from './GithubIntegration.svelte';
  import T3Integration from './T3Integration.svelte';
</script>

<h2 class="settings-h">Integrations</h2>

<Group title="Tools">
  <T3Integration />
  <GithubIntegration />
</Group>
