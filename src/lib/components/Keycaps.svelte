<script lang="ts">
  /** A shortcut drawn as separate keys. The plus signs stay in the text for screen readers. */
  let { keys }: { keys: string[] } = $props();
</script>

<span class="keycaps">{#each keys as key, index (index)}{#if index > 0}<span class="sr-only">{' + '}</span>{/if}<kbd>{key}</kbd>{/each}</span>

<style>
  .keycaps { display: inline-flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 4px; }
</style>
