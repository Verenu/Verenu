<script lang="ts">
  import Icon from '../../components/Icon.svelte';
  import DictateHint from './DictateHint.svelte';

  /** Shown until the first dictation, and for the rest of that visit so the result can be seen. */
  let { keyLabels, android = false, done = false }: { keyLabels: string[]; android?: boolean; done?: boolean } = $props();
</script>

<section class="ui-card first-dictation" class:done>
  <div class="first-text">
    <h2><DictateHint {keyLabels} {android} /></h2>
    {#if done}
      <p class="first-done" role="status"><Icon name="check" stroke={2.25} /> That worked. It is the same in every other app.</p>
    {:else if android}
      <p>The pill sits above your keyboard in any text field. Tap it, talk, and tap again to finish.</p>
    {:else}
      <p>Talk, then let go. Your words appear where the cursor is, in any app.</p>
    {/if}
  </div>
  <textarea class="ui-input" rows="3" data-throwaway-text aria-label="Try dictation here" placeholder={android ? 'Tap here to try it' : 'Click here to try it'}></textarea>
</section>

<style>
  .first-dictation {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: center;
    gap: 20px 28px;
    padding: 24px;
  }
  h2 {
    margin: 0;
    color: var(--ink);
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.015em;
    line-height: 1.8;
  }
  h2 :global(kbd) {
    display: inline-block;
    padding: 5px 11px;
    border-radius: var(--r-sm);
    border-bottom-width: 3px;
    font-size: 15px;
    line-height: 1.3;
  }
  p { margin: 6px 0 0; color: var(--ink-mute); font-size: var(--fs-body); line-height: 1.5; text-wrap: pretty; }
  .first-done { display: flex; align-items: center; gap: 8px; color: var(--ink-soft); }
  .first-done :global(svg) { color: var(--success); }
  textarea { width: 100%; min-height: 84px; resize: none; background: var(--paper); font-size: var(--fs-body); line-height: 1.5; }

  @media (max-width: 720px) {
    .first-dictation { grid-template-columns: minmax(0, 1fr); padding: 20px; }
  }
</style>
