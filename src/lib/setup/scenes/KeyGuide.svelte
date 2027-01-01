<script lang="ts">
  import Dialog from '../../components/Dialog.svelte';
  import { providerGuides, type setupProvider } from '../setupData';

  let { provider, onopen, onclose }: { provider: ReturnType<typeof setupProvider>; onopen: () => void; onclose: () => void } = $props();

  const shots = import.meta.glob('/src/assets/setup/*.png', { eager: true, query: '?url', import: 'default' }) as Record<string, string>;
  const shot = (step: number) => Object.entries(shots).find(([path]) => path.includes(`/${provider.id}-${step}-`))?.[1];
  const name = $derived(provider.name);
  const steps = $derived(provider.id in providerGuides
    ? providerGuides[provider.id as keyof typeof providerGuides].steps
    : provider.steps.map((caption) => ({ caption, alt: '' })));
</script>

<Dialog layer={110} title="Get a key from {name}" description="About a minute. {provider.billing === 'paid' ? `${name} needs a payment method.` : 'The account is free.'}" width={620} class="key-guide" {onclose}>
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
