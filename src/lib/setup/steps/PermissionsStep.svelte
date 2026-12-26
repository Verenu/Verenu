<script lang="ts">
  import MacPermissions from '../../components/MacPermissions.svelte';
  import type { ProviderId } from '../../settings';
  import type { CorePermission } from '../setupBlock';

  let { provider, allCoreGranted = $bindable(false), missingPermission = $bindable(null) }: {
    provider: ProviderId;
    allCoreGranted?: boolean;
    missingPermission?: CorePermission | null;
  } = $props();
</script>

<div class="step perm-step">
  <MacPermissions variant="setup" {provider} bind:allGranted={allCoreGranted} bind:missingPermission />
</div>

<style>
  .perm-step { max-width: 680px; }
</style>
