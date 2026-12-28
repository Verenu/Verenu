<script lang="ts">
  import Dialog from '../Dialog.svelte';
  import Icon from '../Icon.svelte';
  import { setSkillsExcluded } from '../../t3Store.svelte';
  import { filterSkillNames, isSkillExcluded, skillToken, sortedSkillNames } from './t3SkillNames';

  let {
    skills,
    excluded,
    busy = false,
    onpull,
    onclose,
    restoreFocus,
  }: {
    skills: { name: string }[];
    excluded: readonly string[];
    busy?: boolean;
    onpull: () => void;
    onclose: () => void;
    restoreFocus: () => HTMLElement | null;
  } = $props();

  const names = $derived(sortedSkillNames(skills));
  let query = $state('');
  let searchInput = $state<HTMLInputElement | null>(null);
  const visible = $derived(filterSkillNames(names, query));
  const included = $derived(names.filter((name) => !isSkillExcluded(excluded, name)).length);
  const visibleIncluded = $derived(visible.filter((name) => !isSkillExcluded(excluded, name)).length);
  const allVisibleOn = $derived(visible.length > 0 && visibleIncluded === visible.length);

  function toggle(name: string, on: boolean) {
    void setSkillsExcluded([name], !on);
  }

  function toggleVisible() {
    void setSkillsExcluded(visible, allVisibleOn);
  }

  /** Escape clears a search first. The next one closes the dialog. */
  function onSearchKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !query) return;
    event.preventDefault();
    query = '';
  }
</script>

<Dialog title="Skills you can say" description="Only the checked ones are sent to cleanup." width={460} class="skills-dialog" initialFocus={() => searchInput} {restoreFocus} {onclose}>
  {#if names.length}
    <div class="tools">
      <label class="search">
        <Icon name="search" size={15} />
        <input bind:this={searchInput} bind:value={query} class="ui-input" type="search" aria-label="Search skill names" placeholder="Search skill names" autocomplete="off" spellcheck="false" onkeydown={onSearchKeydown} />
      </label>
      <button type="button" class="btn-ghost" disabled={!visible.length} onclick={toggleVisible}>{allVisibleOn ? 'Uncheck' : 'Check'} {query.trim() ? visible.length : 'all'}</button>
    </div>
    <!-- As tall as every name needs, so a search does not resize the dialog. -->
    <ul class="list scrollbar-standard" aria-label="Shared T3 skill names" style:--rows={names.length}>
      {#each visible as name (name)}
        <li>
          <label>
            <input type="checkbox" checked={!isSkillExcluded(excluded, name)} onchange={(event) => toggle(name, event.currentTarget.checked)} />
            <span class="box" aria-hidden="true"><Icon name="check" size={13} stroke={3} /></span>
            <code>{skillToken(name)}</code>
          </label>
        </li>
      {:else}
        <li class="empty">No skill name contains "{query.trim()}".</li>
      {/each}
    </ul>
  {:else}
    <p class="empty">T3 Code has not shared any skills. Turn on skills in T3 Code, then try again.</p>
  {/if}
  {#snippet footer()}
    {#if names.length}<p class="count" aria-live="polite">{included} of {names.length} checked</p>{:else}<button type="button" class="btn-ghost" disabled={busy} onclick={onpull}>Try again</button>{/if}
    <button type="button" class="btn-primary" onclick={onclose}>Done</button>
  {/snippet}
</Dialog>

<style>
  :global(.skills-dialog) { max-height: min(600px, calc(100vh - 40px)); }
  :global(.skills-dialog .dialog-body) { display: flex; flex-direction: column; overflow: hidden; padding-bottom: 0; }
  :global(.skills-dialog .ui-modal-foot) { border-top: 1px solid var(--line-soft); padding-top: 14px; }
  :global(.skills-dialog .ui-modal-actions) { align-items: center; }
  .tools { display: flex; flex: 0 0 auto; gap: 8px; }
  .search { color: var(--ink-mute); flex: 1; min-width: 0; position: relative; }
  .search :global(svg) { left: 11px; pointer-events: none; position: absolute; top: 50%; translate: 0 -50%; }
  .search input { padding-left: 34px; width: 100%; }
  .search input::-webkit-search-cancel-button { appearance: none; }
  .tools button { flex: 0 0 auto; font-variant-numeric: tabular-nums; min-width: 92px; }
  .list { border-top: 1px solid var(--line-soft); box-sizing: border-box; flex: 0 1 calc(var(--rows) * var(--row, 36px) + 13px); list-style: none; margin: 12px 0 0; min-height: 56px; overflow-y: auto; padding: 4px 0 8px; }
  li label { align-items: center; border-radius: var(--r-sm); cursor: pointer; display: flex; gap: 12px; min-height: 36px; padding: 6px 8px; position: relative; }
  @media (hover: hover) { li label:hover { background: var(--control-hover); } }
  li input { cursor: pointer; height: 100%; inset: 0; margin: 0; opacity: 0; position: absolute; width: 100%; }
  .box { align-items: center; background: var(--paper); border: 1px solid var(--line-strong); border-radius: 5px; color: transparent; display: inline-flex; flex: 0 0 auto; height: 18px; justify-content: center; width: 18px; }
  li input:checked + .box { background: var(--ink); border-color: var(--ink); color: var(--paper); }
  li input:focus-visible + .box { outline: 2px solid var(--focus); outline-offset: 2px; }
  code { color: var(--ink-mute); font-family: var(--mono); font-size: var(--fs-small); min-width: 0; overflow-wrap: anywhere; }
  li input:checked ~ code { color: var(--ink-strong); }
  .empty { color: var(--ink-mute); font-size: 13px; line-height: 1.5; margin: 12px 0; }
  .count { color: var(--ink-mute); font-size: var(--fs-small); font-variant-numeric: tabular-nums; margin: 0 auto 0 0; }
  @media (pointer: coarse) { .list { --row: 44px; } li label { min-height: 44px; } }
</style>
