<script lang="ts">
  import { desktopShortcut } from '../../shortcutStatus.svelte';
  import { chordNames } from '../words';

  /** The dictation shortcut drawn as keys, inside a sentence. */
</script>

{#if desktopShortcut('dictation')?.active === null}the button{:else}<span class="chord">{#each chordNames() as name, i (i)}{#if i > 0}<span class="plus">+</span>{/if}<kbd>{name}</kbd>{/each}</span>{/if}

<style>
  .chord { display: inline-flex; align-items: center; gap: 0.18em; white-space: nowrap; }
  .plus { color: var(--ink-faint); font-size: 0.6em; font-weight: 400; }
  kbd {
    padding: 0.24em 0.5em 0.28em; border: 1px solid var(--line-strong); border-radius: 0.34em; background: var(--card); box-shadow: 0 0.09em 0 var(--line-strong);
    color: var(--ink); font: 500 0.62em/1 var(--sans); letter-spacing: 0; transform: translateY(-0.12em);
  }
  :global(p) kbd, :global(p) .plus { font-size: 0.86em; }
</style>
