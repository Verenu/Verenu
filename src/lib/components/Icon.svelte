<script lang="ts">
  import { icons } from '../icons';

  let { name, size = 16, stroke = 1.75 }: { name: keyof typeof icons; size?: number; stroke?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={stroke} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{@html icons[name]}</svg>

<style>
  svg { display: block; flex: 0 0 auto; }
</style>
