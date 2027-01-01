<script lang="ts">
  import type { PlaceLogo } from '../placeLogos';

  let { logo, size }: { logo: PlaceLogo; size: number } = $props();
</script>

<span class="place-logo" style="width: {size}px; height: {size}px;">
  {#if logo.dark === logo.light}<img src={logo.light} alt="" />{:else}<img class="light" src={logo.light} alt="" /><img class="dark" src={logo.dark} alt="" />{/if}
</span>

<style>
  .place-logo { display: block; flex: none; }
  img { display: block; width: 100%; height: 100%; object-fit: contain; }
  .dark { display: none; }
  :global(:root[data-theme='dark']) .light { display: none; }
  :global(:root[data-theme='dark']) .dark { display: block; }
</style>
