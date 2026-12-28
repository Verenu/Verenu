<script lang="ts">
  /** A shortcut drawn as separate keys. The plus signs stay in the text, so it reads and copies as "Super + Ctrl". */
  let { keys }: { keys: string[] } = $props();
</script>

<span class="keycaps">{#each keys as key, index (index)}{#if index > 0}<span class="plus">{' + '}</span>{/if}<kbd>{key}</kbd>{/each}</span>

<style>
  /* Inline, not flex: flex items each become their own line of text. */
  .keycaps { display: inline-block; white-space: nowrap; letter-spacing: normal; text-align: end; }
  .keycaps kbd { display: inline-block; box-shadow: 0 1.5px 0 var(--line-strong); }
  .plus { margin-inline-start: 4px; font-size: 0; }
</style>
