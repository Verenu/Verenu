<script lang="ts">
  let { keyLabels, android = false }: { keyLabels: string[]; android?: boolean } = $props();
</script>

{#if android}Tap the Verenu pill to dictate{:else}Hold {#each keyLabels as label}<kbd>{label}</kbd>{' '}{/each}to dictate{/if}
