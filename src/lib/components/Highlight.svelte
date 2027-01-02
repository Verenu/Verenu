<script lang="ts">
  import type { MatchPart } from '../searchMatch';

  let { parts }: { parts: MatchPart[] } = $props();
</script>

{#each parts as part, i (i)}{#if part.hit}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}
