<script lang="ts">
  import Icon from '../../components/Icon.svelte';
  import type { Fact } from './story';

  let { facts, onpick }: { facts: Fact[]; onpick: (fact: Fact) => void } = $props();
</script>

<section class="noticed" aria-labelledby="noticed-h">
  <h2 class="ui-group-title" id="noticed-h">Worth noticing</h2>
  <ul style:--count={facts.length}>
    {#each facts as fact (fact.id)}
      <li>
        <button type="button" onclick={() => onpick(fact)}>
          <span class="noticed-icon"><Icon name={fact.icon} size={16} /></span>
          <span class="noticed-copy">
            <b>{fact.title}</b>
            <span>{fact.text}</span>
          </span>
        </button>
      </li>
    {/each}
  </ul>
</section>

<style>
  .noticed { margin-top: var(--s-6); }
  .ui-group-title { padding: 0 2px; }
  ul { display: grid; grid-template-columns: repeat(var(--count), minmax(0, 1fr)); gap: var(--s-2) var(--s-4); margin: var(--s-1) calc(var(--s-3) * -1 + 2px) 0; padding: 0; list-style: none; }
  button { display: flex; align-items: flex-start; gap: var(--s-3); width: 100%; height: 100%; padding: 10px var(--s-3); border: 0; border-radius: var(--r-sm); background: transparent; color: inherit; font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { button:hover { background: var(--control-hover); } }
  button:active { background: var(--control-active); }
  button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .noticed-icon { display: grid; place-items: center; flex: 0 0 auto; width: 32px; height: 32px; border-radius: var(--r-sm); background: var(--voice-soft); color: var(--voice); }
  .noticed-copy { min-width: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.45; overflow-wrap: anywhere; }
  .noticed-copy b { display: block; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; line-height: 1.35; }
  @container insights (max-width: 620px) { ul { grid-template-columns: minmax(0, 1fr); gap: 0; } }
</style>
