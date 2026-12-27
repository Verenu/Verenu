<script lang="ts" generics="T extends string">
  import Segmented from '../components/Segmented.svelte';
  import { haptic } from './native';

  /** A setting of a group with its choices side by side, and a way back to the value it would inherit. */
  let { title, value, options, inherited = null, note = '', fallback = '', onpick, onreset }: {
    title: string;
    value: T;
    options: { value: T; label: string }[];
    /** Set when the value shown comes from Everywhere. */
    inherited?: string | null;
    note?: string;
    /** The name of the value Everywhere uses, offered while this group has its own. */
    fallback?: string;
    onpick: (value: T) => void;
    onreset?: () => void;
  } = $props();
</script>

<section class="choice ph-choice" class:inherited={inherited !== null} data-part={title.toLowerCase()}>
  <div class="choice-head">
    <h2>{title}</h2>
    {#if note}<span>{note}</span>
    {:else if inherited !== null}<span>{inherited}</span>
    {:else if onreset}<button type="button" onclick={() => { haptic('light'); onreset(); }}>Use {fallback} from Everywhere</button>{/if}
  </div>
  <Segmented {value} {options} label={title} onchange={(next) => { haptic('tick'); onpick(next); }} />
</section>

<style>
  .choice { margin-top: 20px; }
  .choice-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: 24px; margin-bottom: 8px; color: var(--ink-mute); font-size: 14px; }
  h2 { margin: 0; color: var(--ink); font-size: 16px; font-weight: 600; }
  button { min-height: 48px; margin: -14px 0; padding: 0; border: 0; background: none; color: var(--ink); font: inherit; font-weight: 600; text-align: right; text-decoration: underline; text-decoration-color: var(--rest); text-underline-offset: 3px; }
  button:active { opacity: 0.6; }
</style>
