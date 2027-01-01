<script lang="ts" generics="SortKey extends string">
  import Icon from '../components/Icon.svelte';
  import Segmented from '../components/Segmented.svelte';

  let {
    search = $bindable(),
    sort = $bindable(),
    placeholder,
    searchLabel,
    actionLabel,
    onAdd,
    sortLabels,
  }: {
    search: string;
    sort: SortKey;
    placeholder: string;
    searchLabel: string;
    actionLabel: string;
    sortLabels: { key: SortKey; label: string }[];
    onAdd: () => void;
  } = $props();
</script>

<div class="toolbar">
  <div class="search">
    <Icon name="search" size={14} />
    <input class="ui-input ui-input--dense" type="text" {placeholder} bind:value={search} aria-label={searchLabel} />
    {#if search}<button type="button" class="icon-btn clear" onclick={() => { search = ''; }} aria-label="Clear"><Icon name="close" size={13} /></button>{/if}
  </div>
  <Segmented value={sort} label="Sort by" optionClass="sort-pill" options={sortLabels.map(({ key, label }) => ({ value: key, label }))} onchange={(value) => { sort = value; }} />
  <button type="button" class="btn-primary btn-compact add" onclick={onAdd}><Icon name="plus" size={14} />{actionLabel}</button>
</div>

<style>
  .toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); margin-bottom: var(--s-3); }
  .search { position: relative; display: flex; flex: 1 1 220px; align-items: center; min-width: 160px; color: var(--ink-faint); }
  .search > :global(svg) { position: absolute; left: 10px; pointer-events: none; }
  .search input { width: 100%; min-width: 0; height: 32px; padding-inline: 32px 30px; }
  .clear { position: absolute; right: 4px; width: 24px; height: 24px; }
  .add { min-height: 32px; }
  :global(:root[data-phone]) .add { flex-basis: 100%; }
</style>
