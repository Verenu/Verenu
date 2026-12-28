<script lang="ts">
  import { phone } from '../../phone/phone.svelte';
  import DesktopModels from './desktopModels/DesktopModels.svelte';
  import PhoneModels from './PhoneModels.svelte';
</script>

{#if phone.on}<PhoneModels />{:else}<DesktopModels />{/if}
