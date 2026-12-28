<script lang="ts">
  import type { MatchPart } from '../searchMatch';

  /** Text with the found parts marked. The words stay one run of text, so copying and measuring see no difference. */
  let { parts }: { parts: MatchPart[] } = $props();
</script>

{#each parts as part, i (i)}{#if part.hit}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}
