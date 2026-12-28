<script lang="ts">
  import AppIcon from '../components/AppIcon.svelte';
  import ContextIcon from '../components/ContextIcon.svelte';
  import Dialog from '../components/Dialog.svelte';
  import Icon from '../components/Icon.svelte';
  import SiteIcon from '../components/SiteIcon.svelte';
  import type { Context } from '../stores';
  import { activeDayCount } from '../views/insights/analytics';
  import ActivityChart from '../views/insights/ActivityChart.svelte';
  import type { GithubSnapshot } from '../views/insights/github';
  import { fmtDayLong, fmtHour, fmtNumber } from '../views/insights/helpers';
  import { hasUnknownPrice, money } from '../views/insights/overview';
  import { estimateCost, type PricingSnapshot } from '../views/insights/pricing';
  import { setTypingWpm, typing, TYPING_MAX, TYPING_MIN } from '../views/insights/session.svelte';
  import { fmtSpokenDuration, fmtWait, keptShare, peakHour, savedAgainstTyping, type ChartMetric, type InsightsTab } from '../views/insights/story';
  import type { InsightsPayload, InsightsPlace } from '../views/insights/types';
  import { haptic } from './native';

  let { data, pricing, metric, github = null, rangeText, placeName, contexts, activeContext, onmetric, onopen, oncontext }: {
    data: InsightsPayload;
    pricing: PricingSnapshot | null;
    metric: ChartMetric;
    github?: GithubSnapshot | null;
    rangeText: string;
    placeName: (name: string, kind: InsightsPlace['kind']) => string;
    contexts: Context[];
    activeContext: Context | null;
    onmetric: (metric: ChartMetric) => void;
    onopen: (tab: InsightsTab) => void;
    oncontext: (id: number | null) => void;
  } = $props();

  const METRICS: { id: ChartMetric; label: string }[] = [{ id: 'words', label: 'Words' }, { id: 'saved', label: 'Time saved' }, { id: 'pace', label: 'Pace' }];

  const quiet = $derived(data.totals.total_transcriptions === 0);
  const lastActive = $derived([...data.streak_daily].reverse().find((day) => day.words > 0));
  const figure = $derived.by(() => {
    if (metric === 'saved') {
      const [value, unit] = fmtSpokenDuration(savedAgainstTyping(data, typing.wpm)).split(' ');
      return { value, unit: `${unit} saved in` };
    }
    if (metric === 'pace') return { value: data.totals.avg_wpm > 0 ? fmtNumber(data.totals.avg_wpm) : '–', unit: 'words a minute in' };
    return { value: fmtNumber(data.totals.words_in_range), unit: data.totals.words_in_range === 1 ? 'word in' : 'words in' };
  });

  // Under three days there is no habit to name yet.
  const hour = $derived(activeDayCount(data.daily) >= 3 ? peakHour(data.hourly) : null);
  const loudest = $derived(Math.max(1, ...data.hourly));
  const places = $derived(data.places.top.slice(0, 3));
  const most = $derived(Math.max(1, places[0]?.words ?? 0));
  const teach = $derived(data.vocabulary.suggestions);
  const cost = $derived.by(() => {
    const summary = estimateCost(data.providers, pricing);
    if (summary.total > 0) return `About ${money(summary.total)} in ${rangeText}`;
    return summary.rows.length > 0 && !hasUnknownPrice(summary.rows) ? `Free in ${rangeText}` : '';
  });

  let picking = $state(false);
  let tuning = $state(false);
  let lastBar: number | null = null;
  function onbar(index: number | null) {
    if (index !== null && index !== lastBar) haptic('tick');
    lastBar = index;
  }
</script>

<header class="big">
  <div>
    <p class="number ui-num">{figure.value}</p>
    <p class="unit">{#if quiet}Nothing dictated in {rangeText}.{#if lastActive}{' '}The last time was {fmtDayLong(lastActive.day)}.{/if}{:else}{figure.unit} {rangeText}{/if}</p>
  </div>
  {#if contexts.length > 1 || activeContext}
    <button type="button" class="scope" aria-haspopup="dialog" aria-label="Context group: {activeContext?.name ?? 'All groups'}" onclick={() => (picking = true)}><span>{activeContext?.name ?? 'All groups'}</span><Icon name="chevronDown" size={16} /></button>
  {/if}
</header>

{#if !quiet || github}
  <div class="chart"><ActivityChart daily={data.daily} {metric} kept={keptShare(data)} {github} {rangeText} plain onactive={onbar} /></div>
{/if}

{#if !quiet}
  <div class="metrics" role="group" aria-label="Show in chart">
    {#each METRICS as item (item.id)}
      <button type="button" aria-pressed={metric === item.id} onclick={() => { if (metric !== item.id) { haptic('tick'); onmetric(item.id); } }}>{item.label}</button>
    {/each}
  </div>
  {#if metric === 'saved'}<button type="button" class="against" aria-haspopup="dialog" onclick={() => (tuning = true)}>Compared with typing {typing.wpm} words a minute</button>{/if}
{/if}

<div class="stories">
  {#snippet story(tab: InsightsTab, title: string, body?: import('svelte').Snippet)}
    <button type="button" class="story" data-insight={tab} onclick={() => onopen(tab)}>
      <span class="story-head">{title}<Icon name="chevronRight" size={20} /></span>
      {@render body?.()}
    </button>
  {/snippet}

  {#snippet hours()}
    <span class="hours" aria-hidden="true">{#each data.hourly as words, i (i)}<i class:loud={hour && Math.abs(i - hour.hour) <= 1 && words >= loudest * 0.6} style:height="{Math.max(4, (words / loudest) * 100)}%"></i>{/each}</span>
    <span class="hours-axis" aria-hidden="true"><i>{fmtHour(0)}</i><i>{fmtHour(6)}</i><i>Noon</i><i>{fmtHour(18)}</i></span>
  {/snippet}
  {@render story('habits', hour ? `You talk most around ${fmtHour(hour.hour)}` : 'Your habits', hours)}

  {#snippet apps()}
    {#each places as place, i (`${place.kind}:${place.name}`)}
      {@const name = placeName(place.name, place.kind)}
      <span class="place">
        {#if place.kind === 'site'}<SiteIcon domain={place.name} size={20} />{:else}<AppIcon exe={place.name} label={name} size={20} />{/if}
        <span class="place-name">{name}</span><b class="ui-num">{fmtNumber(place.words)}</b>
        <span class="track" aria-hidden="true"><i class:loud={i === 0} style:width="{(place.words / most) * 100}%"></i></span>
      </span>
    {/each}
  {/snippet}
  {@render story('places', places[0] ? `Mostly in ${placeName(places[0].name, places[0].kind)}` : 'Apps and sites', apps)}

  {#snippet words()}
    {@const text = teach.length ? teach.slice(0, 3).map((item) => item.correct).join(', ') : data.fillers.removed > 0 ? `${fmtNumber(data.fillers.removed)} filler words removed` : ''}
    {#if text}<span class="line">{text}</span>{/if}
  {/snippet}
  {@render story('words', teach.length ? `${fmtNumber(teach.length)} ${teach.length === 1 ? 'word' : 'words'} to teach Verenu` : 'Your words', words)}

  {#snippet speed()}{#if cost}<span class="line">{cost}</span>{/if}{/snippet}
  {@render story('speed', data.speed.measured > 0 ? `${fmtWait(data.speed.median_ms)} from voice to text` : 'Speed and cost', speed)}
</div>

{#if picking}
  <Dialog title="Show" onclose={() => (picking = false)}>
    <div class="ph-options" role="radiogroup" aria-label="Context group">
      {#each [null, ...contexts] as context (context?.id ?? 0)}
        <button type="button" class="ph-option" role="radio" aria-checked={(activeContext?.id ?? null) === (context?.id ?? null)} onclick={() => { haptic('tick'); picking = false; oncontext(context?.id ?? null); }}>
          {#if !context}<Icon name="layers" size={22} />{:else if context.is_everywhere}<Icon name="globe" size={22} />{:else}<ContextIcon icon={context.icon} size={22} />{/if}
          <span>{context?.name ?? 'All groups'}</span><Icon name="check" size={20} />
        </button>
      {/each}
    </div>
  </Dialog>
{/if}

{#if tuning}
  <Dialog title="Your typing speed" onclose={() => (tuning = false)}>
    <p class="wpm ui-num">{typing.wpm} <small>words a minute</small></p>
    <input class="wpm-range" type="range" min={TYPING_MIN} max={TYPING_MAX} step="1" value={typing.wpm} aria-label="Typing speed in words a minute"
      style:--pct="{((typing.wpm - TYPING_MIN) / (TYPING_MAX - TYPING_MIN)) * 100}%" oninput={(event) => { setTypingWpm(event.currentTarget.valueAsNumber); if (typing.wpm % 5 === 0) haptic('tick'); }} />
  </Dialog>
{/if}

<style>
  p { margin: 0; }
  .big { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; padding: 22px 0 46px; }
  .number { color: var(--ink); font-size: clamp(54px, 16.4vw, 68px); font-weight: 600; letter-spacing: -0.045em; line-height: 1; }
  .unit { margin-top: 8px; color: var(--ink-mute); font-size: 17px; text-wrap: pretty; }
  .scope { display: inline-flex; flex: 0 1 auto; align-items: center; gap: 4px; min-width: 0; min-height: 48px; margin: -4px 0 0; padding: 0; border: 0; background: none; color: var(--ink-mute); font: inherit; font-size: 15px; }
  .scope span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .scope:active, .against:active { opacity: 0.6; }

  .chart :global(.plot:focus-visible) { outline-offset: 4px; }
  .chart :global(.axis) { font-size: 12px; }
  .metrics { display: flex; gap: 4px; margin: 14px -12px 0; }
  .metrics button { min-height: 48px; padding: 0 12px; border: 0; background: none; color: var(--ink-mute); font: inherit; font-size: 16px; font-weight: 500; transition: color 160ms; }
  .metrics button[aria-pressed='true'] { color: var(--ink); font-weight: 600; }
  .metrics button:active { opacity: 0.6; }
  .against { min-height: 48px; margin: -8px 0 0; padding: 0; border: 0; background: none; color: var(--ink-mute); font: inherit; font-size: 14px; text-align: left; text-decoration: underline; text-decoration-color: var(--line-strong); text-underline-offset: 4px; }

  .stories { margin-top: 16px; }
  .story { display: block; width: 100%; padding: 22px 0; border: 0; border-top: 1px solid var(--line); background: none; color: var(--ink); font: inherit; text-align: left; transition: opacity 160ms; }
  .story:active { opacity: 0.6; }
  .story-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 20px; font-weight: 600; letter-spacing: -0.015em; line-height: 1.3; }
  .story-head > :global(svg) { color: var(--ink-mute); }
  .hours { display: flex; align-items: center; gap: 1.6%; height: 92px; margin-top: 14px; }
  .hours i { flex: 1; border-radius: 99px; background: var(--rest); }
  .hours i.loud, .track i.loud { background: var(--voice); }
  .hours-axis { display: grid; grid-template-columns: repeat(4, 1fr); margin-top: 8px; color: var(--ink-mute); font-size: 12px; }
  .hours-axis i { font-style: normal; }
  .place { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: 8px 10px; margin-top: 16px; font-size: 15px; font-weight: 500; }
  .place-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .place b { font-weight: 600; }
  .track { grid-column: 1 / -1; height: 6px; }
  .track i { display: block; min-width: 6px; height: 100%; border-radius: 6px; background: var(--rest); }
  .line { display: block; margin-top: 8px; color: var(--ink-mute); font-size: 16px; line-height: 1.4; }

  .wpm { color: var(--ink); font-size: 40px; font-weight: 600; letter-spacing: -0.03em; }
  .wpm small { color: var(--ink-mute); font-size: 16px; font-weight: 400; letter-spacing: 0; }
  .wpm-range { width: 100%; margin: 12px 0 20px; }
</style>
