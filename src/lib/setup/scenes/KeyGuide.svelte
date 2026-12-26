<script lang="ts">
  import Dialog from '../../components/Dialog.svelte';
  import { providerGuides } from '../setupData';
  import type { KeyProvider } from '../setupFlow.svelte';

  let { provider, name, onopen, onclose }: { provider: KeyProvider; name: string; onopen: () => void; onclose: () => void } = $props();

  const shots = import.meta.glob('/src/assets/setup/*.png', { eager: true, query: '?url', import: 'default' }) as Record<string, string>;
  const shot = (step: number) => Object.entries(shots).find(([path]) => path.includes(`/${provider}-${step}-`))?.[1];
  const steps = $derived(providerGuides[provider].steps);
</script>

<Dialog layer={110} title="Get a key from {name}" description="About a minute. You need a {name} account{provider === 'openai' ? ' with billing' : ', which is free'}." width={620} class="key-guide" {onclose}>
  <ol>
    {#each steps as step, i (step.caption)}
      <li>
        <span>{step.caption}</span>
        {#if shot(i + 1)}<img src={shot(i + 1)} alt={step.alt} loading="lazy" />{/if}
      </li>
    {/each}
    <li><span>Come back here and paste it</span></li>
  </ol>
  {#snippet footer()}
    <button class="btn-ghost" onclick={onclose}>Close</button>
    <button class="btn-primary" onclick={onopen}>Open {name}</button>
  {/snippet}
</Dialog>

<style>
  ol { display: grid; gap: 20px; margin: 0; padding: 0; list-style: none; counter-reset: step; }
  li { display: grid; gap: 10px; font-size: 14px; font-weight: 500; color: var(--ink); counter-increment: step; }
  li span::before { content: counter(step) '. '; color: var(--ink-mute); font-variant-numeric: tabular-nums; }
  img { display: block; width: 100%; height: auto; border: 1px solid var(--line); border-radius: var(--r-sm); }
</style>
