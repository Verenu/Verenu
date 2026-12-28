<script lang="ts">
  import Icon from '../Icon.svelte';

  /** How to get a key: open the site, then do this there. */
  let { site, url, steps }: { site: string; url: string; steps: string[] } = $props();

  async function openSite() {
    try {
      const { open } = await import('@tauri-apps/plugin-shell');
      await open(url);
    } catch {
      window.open(url, '_blank', 'noopener');
    }
  }
</script>

<ol class="steps">
  {#each steps as step, index (step)}
    <li>
      <div>
        {#if index === 0}<button type="button" class="ui-link site" onclick={openSite}>Open {site}<Icon name="external" size={13} /></button>{/if}
        <span>{step}</span>
      </div>
    </li>
  {/each}
</ol>

<style>
  .steps { list-style: none; counter-reset: step; display: grid; gap: 6px; margin: 0; padding: 0; color: var(--ink-soft); font-size: var(--fs-body); line-height: 1.45; }
  .steps li { counter-increment: step; display: grid; grid-template-columns: 14px minmax(0, 1fr); align-items: baseline; column-gap: 8px; }
  .steps li::before { content: counter(step); color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; }
  .steps div { display: flex; flex-wrap: wrap; align-items: baseline; gap: 2px 8px; }
  .site { display: inline-flex; align-items: center; gap: 5px; }
</style>
