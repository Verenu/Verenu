<script lang="ts">
  import { writingStylePreview } from '../setupData';
  import type { SetupFlow } from '../setupFlow.svelte';
  import type { LivingMark } from './mark';
  import Writer from './Writer.svelte';

  /** One rambling sentence, written again by the bars each time a choice changes how Verenu writes. */
  let { mark, flow, onwriting, onwritten }: { mark: LivingMark; flow: SetupFlow; onwriting: () => void; onwritten: () => void } = $props();
  const sample = $derived(writingStylePreview(flow.cleanupLevel, flow.tone));
  $effect.pre(() => { void sample.after; onwriting(); });
</script>

<div class="sample">
  <p class="said">{sample.before}</p>
  <div class="reply" data-testid="setup-sample">{#key sample.after}<Writer text={sample.after} {mark} auto hold={350} ondone={onwritten} />{/key}</div>
</div>

<style>
  .sample { width: min(100%, clamp(420px, 40vw, 600px)); margin: 0 auto; font-size: clamp(16px, 1.35vw, 20px); line-height: 1.4; }
  .said { margin: 0 0 12px; padding-inline: 19px; color: var(--ink-mute); }
  .reply { padding: 11px 18px; border: 1px solid var(--ink); border-radius: 23px; background: var(--card); color: var(--ink); }
  @media (max-height: 699px), (max-width: 759px) { .said { display: none; } }
</style>
