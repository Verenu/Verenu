<script lang="ts">
  import AppIcon from '../../components/AppIcon.svelte';
  import Icon from '../../components/Icon.svelte';
  import SiteIcon from '../../components/SiteIcon.svelte';
  import { fmtNumber } from './helpers';
  import HoursChart from './HoursChart.svelte';
  import { hasUnknownPrice, overviewFacts, type InsightsRow } from './overview';
  import { estimateCost, type PricingSnapshot } from './pricing';
  import type { InsightsTab } from './story';
  import type { InsightsPayload, InsightsPlace } from './types';
  import WeekdayChart from './WeekdayChart.svelte';

  /** The rest of the page: the answers people come for, each with a way to see more of it. */
  let { data, rows, pricing, placeName, onopen }: {
    data: InsightsPayload;
    rows: InsightsRow[];
    pricing: PricingSnapshot | null;
    placeName: (name: string, kind: InsightsPlace['kind']) => string;
    onopen: (tab: InsightsTab) => void;
  } = $props();

  const row = (tab: InsightsTab) => rows.find((entry) => entry.tab === tab)!;
  const places = $derived(data.places.top.slice(0, 5));
  const mostPlace = $derived(Math.max(1, places[0]?.words ?? 0));
  const words = $derived(data.words.top.slice(0, 5));
  const mostWord = $derived(Math.max(1, words[0]?.count ?? 0));
  const facts = $derived(overviewFacts(data, pricing));
  const cost = $derived(estimateCost(data.providers, pricing));
  const partial = $derived(cost.total > 0 && hasUnknownPrice(cost.rows));
  // Every row shares one count column, as wide as the longest count in the list.
  const digits = (counts: number[]) => `${Math.max(0, ...counts.map((count) => fmtNumber(count).length))}ch`;
</script>

{#snippet head(tab: InsightsTab, value = '')}
  {@const { label } = row(tab)}
  <h2 class="head">
    <button type="button" data-insight={tab} onclick={() => onopen(tab)}>
      <span class="title">{label}</span>
      <span class="value">{value}</span>
      <span class="go"><Icon name="chevronRight" size={15} /></span>
    </button>
  </h2>
{/snippet}

{#snippet bar(fraction: number, first: boolean)}
  <span class="rank-track" aria-hidden="true"><span class:strong={first} style:width="{Math.max(0.006, fraction) * 100}%"></span></span>
{/snippet}

<section class="part">
  {@render head('habits', row('habits').value)}
  <div class="two">
    <div><p class="caption">By time of day</p><HoursChart hourly={data.hourly} /></div>
    <div><p class="caption">By day of the week</p><WeekdayChart daily={data.daily} /></div>
  </div>
</section>

<div class="two parts">
  <section class="part">
    {@render head('places', data.places.count > places.length ? `${fmtNumber(data.places.count)} in all` : '')}
    {#if places.length}
      <ol class="list" style:--digits={digits(places.map((place) => place.words))}>
        {#each places as place, i (`${place.kind}:${place.name}`)}
          {@const name = placeName(place.name, place.kind)}
          <li>
            <span class="name">{#if place.kind === 'site'}<SiteIcon domain={place.name} size={18} />{:else}<AppIcon exe={place.name} label={name} size={18} />{/if}<span title={name}>{name}</span></span>
            {@render bar(place.words / mostPlace, i === 0)}
            <span class="num ui-num">{fmtNumber(place.words)}</span>
          </li>
        {/each}
      </ol>
    {:else}<p class="none">No apps or sites are known for this period.</p>{/if}
  </section>

  <section class="part">
    {@render head('words', row('words').value)}
    {#if words.length}
      <ol class="list" style:--digits={digits(words.map((entry) => entry.count))}>
        {#each words as entry, i (entry.word)}
          <li><span class="name"><span title={entry.word}>{entry.word}</span></span>{@render bar(entry.count / mostWord, i === 0)}<span class="num ui-num">{fmtNumber(entry.count)}</span></li>
        {/each}
      </ol>
    {:else}<p class="none">The text from this period is gone, or there is too little of it.</p>{/if}
  </section>
</div>

{#if facts.length || data.providers.length}
  <section class="part">
    {@render head('speed')}
    {#if facts.length}
      <dl class="facts">{#each facts as fact (fact.label)}<div><dt>{fact.label}</dt><dd class="ui-num">{fact.value}</dd></div>{/each}</dl>
      {#if partial}<p class="none note">Models with no known price are left out.</p>{/if}
    {:else}<p class="none">No wait or price is known for the models you used.</p>{/if}
  </section>
{/if}

<style>
  .part { min-width: 0; margin-top: var(--s-8); }
  .two { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--s-6) 48px; }
  .parts { row-gap: 0; }
  .parts > .part { margin-top: var(--s-8); }
  .two > div { min-width: 0; }

  .head { margin: 0 0 var(--s-4); border-bottom: 1px solid var(--line-soft); font: inherit; }
  .head button { display: flex; align-items: baseline; gap: var(--s-3); width: calc(100% + 2 * var(--s-2)); margin: 0 calc(-1 * var(--s-2)); padding: 7px var(--s-2) 9px; border: 0; border-radius: var(--r-sm) var(--r-sm) 0 0; background: transparent; color: var(--ink-faint); font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), color var(--ui-duration-fast) var(--ui-ease-out); }
  .title { flex: 0 0 auto; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; }
  .value { flex: 1 1 auto; min-width: 0; overflow: hidden; color: var(--ink-mute); font-size: var(--fs-small); text-align: right; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }
  .go { display: grid; align-self: center; transition: transform var(--ui-duration-base) var(--ui-ease-out); }
  @media (hover: hover) {
    .head button:hover { background: var(--control-hover); color: var(--ink-strong); }
    .head button:hover .go { transform: translateX(3px); }
  }
  .head button:active { background: var(--control-active); }
  .head button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }

  .caption { margin: 0 0 var(--s-3); color: var(--ink-mute); font-size: var(--fs-small); }
  .note { margin-top: var(--s-3); }
  .none { margin: 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }

  .list { margin: 0; padding: 0; list-style: none; }
  .list li { display: grid; grid-template-columns: minmax(0, 132px) minmax(0, 1fr) max(56px, var(--digits)); align-items: center; gap: var(--s-3); min-height: 32px; color: var(--ink-strong); font-size: var(--fs-body); }
  .name { display: flex; align-items: center; gap: 9px; min-width: 0; }
  .name > span:last-child { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .num { color: var(--ink-soft); font-size: var(--fs-small); text-align: right; }
  .list .rank-track > :global(span) { transform-origin: 0 50%; animation: grow 520ms var(--ui-ease-out) backwards; }
  .list li:nth-child(2) .rank-track > :global(span) { animation-delay: 35ms; }
  .list li:nth-child(3) .rank-track > :global(span) { animation-delay: 70ms; }
  .list li:nth-child(4) .rank-track > :global(span) { animation-delay: 105ms; }
  .list li:nth-child(5) .rank-track > :global(span) { animation-delay: 140ms; }
  @keyframes grow { from { transform: scaleX(0); } }

  .facts { display: grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap: var(--s-4) var(--s-6); margin: 0; }
  dt { color: var(--ink-mute); font-size: var(--fs-small); }
  dd { margin: 2px 0 0; color: var(--ink-strong); font-size: var(--fs-heading); font-weight: 600; line-height: 1.4; }

  @media (prefers-reduced-motion: reduce) { .list .rank-track > :global(span) { animation: none; } }
  @container insights (max-width: 620px) { .two { grid-template-columns: minmax(0, 1fr); } }
</style>
