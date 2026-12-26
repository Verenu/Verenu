<script lang="ts">
  import AppIcon from '../../components/AppIcon.svelte';
  import ContextIcon from '../../components/ContextIcon.svelte';
  import EmptyState from '../../components/EmptyState.svelte';
  import Icon from '../../components/Icon.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import type { Context } from '../../stores';
  import { contextShares } from './analytics';
  import { fmtNumber } from './helpers';
  import { fmtChange } from './story';
  import type { InsightsPayload, InsightsPlace } from './types';

  let {
    data,
    contexts,
    groups,
    placeName,
    oncontext,
  }: {
    data: InsightsPayload;
    contexts: Context[];
    /** The same period without a group chosen, so the list keeps every group. */
    groups: InsightsPayload | null;
    placeName: (name: string, kind: InsightsPlace['kind']) => string;
    /** Picks one group, or all of them again with null. */
    oncontext: (id: number | null) => void;
  } = $props();

  const SHORT_LIST = 8;
  let showAll = $state(false);

  const places = $derived(data.places);
  const rows = $derived(showAll ? places.top : places.top.slice(0, SHORT_LIST));
  const most = $derived(Math.max(1, places.top[0]?.words ?? 0));
  const compared = $derived(places.prev_comparable);
  const anyChange = $derived(compared && rows.some((place) => place.prev_words > 0));
  const missing = $derived(Math.max(0, data.totals.total_transcriptions - places.dictations));

  const byId = $derived(new Map(contexts.map((context) => [context.id, context])));
  const shares = $derived(groups ? contextShares(groups.contexts, groups.totals.words_in_range, 8) : []);
</script>

{#snippet bar(fraction: number, strong: boolean)}
  <span class="rank-track" aria-hidden="true"><span class:strong style:width="{(Math.max(0.006, fraction)) * 100}%"></span></span>
{/snippet}

{#if places.top.length > 0}
  <section class="block" aria-labelledby="places-h">
    <h2 class="sr" id="places-h">Apps and sites</h2>
    <table class="rank-table">
      {#if anyChange}<thead class="wide-only"><tr><td></td><td class="num compared">vs previous {data.range_days} days</td><td></td></tr></thead>{/if}
      <tbody>
        {#each rows as place, i (`${place.kind}:${place.name}`)}
          {@const name = placeName(place.name, place.kind)}
          {@const change = fmtChange(place.words, place.prev_words)}
          <tr>
            <th scope="row">
              <span class="place">
                {#if place.kind === 'site'}<SiteIcon domain={place.name} size={18} />{:else}<AppIcon exe={place.name} label={name} size={18} />{/if}
                <span class="place-name" title={name}>{name}</span>
              </span>
              {@render bar(place.words / most, i === 0)}
            </th>
            {#if compared}
              <td class="num wide-only">
                {#if place.prev_words > 0 && change && change.direction !== 'same'}<span class="change {change.direction}"><Icon name={change.direction === 'up' ? 'arrowUp' : 'arrowDown'} size={12} stroke={2.25} /><span class="sr">{change.direction === 'up' ? 'Up' : 'Down'}</span>{change.text}</span>
                {/if}
              </td>
            {/if}
            <td class="num strong">{fmtNumber(place.words)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if missing > 0}<p class="note">{fmtNumber(missing)} deleted dictations are not counted.</p>{/if}
    {#if places.top.length > SHORT_LIST}
      <button type="button" class="btn-quiet btn-compact more" aria-expanded={showAll} onclick={() => (showAll = !showAll)}>{showAll ? 'Show fewer' : `Show ${places.top.length - SHORT_LIST} more`}</button>
    {/if}
  </section>
{:else}
  <div>
    <EmptyState icon="apps" title="No apps or sites to show" description={missing > 0 ? 'The dictations from this period are no longer in your history, and the app they went to was deleted with them.' : 'Verenu could not tell which app these dictations went to.'} />
  </div>
{/if}

{#if shares.length > 0}
  <section class="block" aria-labelledby="contexts-h">
    <h2 id="contexts-h">Context groups</h2>
    <ul class="contexts">
      {#each shares as share (share.contextId ?? 'other')}
        {@const context = share.contextId === null ? null : byId.get(share.contextId) ?? null}
        <li>
          {#if context}
            {@const chosen = data.context_id === context.id}
            <button type="button" aria-pressed={chosen} title={chosen ? 'Show every group' : `Show only ${context.name}`} onclick={() => oncontext(chosen ? null : context.id)}>
              <span class="place">
                <span class="context-icon" style:color={context.color}>{#if context.is_everywhere}<Icon name="globe" size={16} />{:else}<ContextIcon icon={context.icon} size={16} />{/if}</span>
                <span class="place-name" title={context.name}>{context.name}</span>
              </span>
              <span class="go">{#if chosen}<Icon name="check" size={14} />{/if}</span>
              <span class="num strong">{fmtNumber(share.words)}</span>
            </button>
          {:else}
            <div>
              <span class="place"><span class="context-icon"><Icon name="more" size={16} /></span><span class="place-name">{share.contextId === null ? 'No group' : 'Deleted group'}</span></span>
              <span class="go"></span>
              <span class="num strong">{fmtNumber(share.words)}</span>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .place { display: flex; align-items: center; gap: 10px; min-width: 0; }
  .place-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .compared.compared { padding-block: 0 4px; border-top: 0; color: var(--ink-mute); font-size: var(--fs-caption); }
  .change { display: inline-flex; align-items: center; justify-content: flex-end; gap: 3px; }
  .change.up { color: var(--ink-strong); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .more { margin: var(--s-2) 0 0 calc(var(--s-3) * -1); }
  .contexts { margin: var(--s-2) calc(var(--s-2) * -1) calc(var(--s-1) * -1); padding: 0; list-style: none; }
  .contexts button, .contexts div { display: grid; grid-template-columns: minmax(0, 1fr) 14px auto; align-items: center; gap: var(--s-3); width: 100%; min-height: 44px; padding: 6px var(--s-2); border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-strong); font: inherit; font-size: var(--fs-body); text-align: left; }
  .contexts button { cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { .contexts button:hover { background: var(--control-hover); } }
  .contexts button[aria-pressed='true'] { background: var(--control-active); }
  .contexts button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .context-icon { display: grid; place-items: center; flex: 0 0 auto; width: 18px; color: var(--ink-mute); }
  .num { text-align: right; font-variant-numeric: tabular-nums; }
  .strong { font-weight: 600; }
  .go { display: grid; color: var(--ink-strong); }
</style>
