<script lang="ts">
  import { untrack } from 'svelte';
  import { Tween } from 'svelte/motion';
  import { quartOut } from 'svelte/easing';
  import Dropdown from '../../components/Dropdown.svelte';
  import Icon from '../../components/Icon.svelte';
  import { menuPop, reducedMotionEnabled, travel } from '../../motion';
  import ActivityChart from './ActivityChart.svelte';
  import type { GithubSnapshot } from './github';
  import { fmtDayLong, fmtNumber } from './helpers';
  import type { InsightsRow } from './overview';
  import OverviewDetails from './OverviewDetails.svelte';
  import type { PricingSnapshot } from './pricing';
  import { setTypingWpm, typing, TYPING_MAX, TYPING_MIN } from './session.svelte';
  import { fmtChange, fmtSpokenDuration, keptShare, savedAgainstTyping, type ChartMetric, type InsightsTab } from './story';
  import type { InsightsPayload, InsightsPlace } from './types';

  let { data, metric, rows, pricing = null, github = null, rangeText, placeName, onmetric, onopen }: {
    data: InsightsPayload;
    metric: ChartMetric;
    rows: InsightsRow[];
    pricing?: PricingSnapshot | null;
    github?: GithubSnapshot | null;
    rangeText: string;
    placeName: (name: string, kind: InsightsPlace['kind']) => string;
    onmetric: (metric: ChartMetric) => void;
    onopen: (tab: InsightsTab) => void;
  } = $props();

  let speedOpen = $state(false);
  let slider = $state<HTMLInputElement | null>(null);
  $effect(() => { if (speedOpen) slider?.focus(); });

  // Another period counts from the old figure to the new one.
  const targets = $derived([data.totals.words_in_range, savedAgainstTyping(data, typing.wpm), data.totals.avg_wpm]);
  const counted = new Tween(untrack(() => targets), { easing: quartOut });
  $effect(() => { void counted.set(targets, { duration: reducedMotionEnabled() || speedOpen ? 0 : 480 }); });

  function figuresOf([words, ms, wpm]: number[]): { metric: ChartMetric; label: string; value: string; unit: string }[] {
    const [value, unit = ''] = fmtSpokenDuration(ms).split(' ');
    return [
      { metric: 'words', label: 'Words', value: fmtNumber(words), unit: '' },
      { metric: 'saved', label: 'Time saved', value, unit },
      { metric: 'pace', label: 'Pace', value: wpm > 0 ? fmtNumber(wpm) : '–', unit: wpm > 0 ? 'wpm' : '' },
    ];
  }
  const figures = $derived(figuresOf(targets));
  const moving = $derived(figuresOf(counted.current));
  const quiet = $derived(data.totals.total_transcriptions === 0);
  /** One plain sentence about the chosen figure, for the line under the chart. */
  const remark = $derived.by(() => {
    const { words_in_range: words, words_prev_range: before, best_wpm: best } = data.totals;
    if (metric === 'pace') return best > 0 ? `Your fastest dictation was ${fmtNumber(best)} words a minute.` : '';
    const change = data.range_days > 0 && before > 0 ? fmtChange(words, before) : null;
    if (!change) return '';
    const past = `the ${data.range_days} days before`;
    return change.direction === 'same' ? `About as much as in ${past}.` : `${change.direction === 'up' ? 'Up' : 'Down'} ${change.text} from ${past}.`;
  });
  const lastActive = $derived([...data.streak_daily].reverse().find((day) => day.words > 0));
</script>

{#if quiet}
  <p class="quiet">Nothing dictated in {rangeText}.{#if lastActive}{' '}The last time was {fmtDayLong(lastActive.day)}.{/if}</p>
{:else}
  <div class="figures" role="group" aria-label="Show in chart">
    {#each figures as figure, index (figure.metric)}
      <button type="button" class="figure" aria-pressed={metric === figure.metric} aria-label={[figure.label, figure.value, figure.unit].filter(Boolean).join(' ')} onclick={() => onmetric(figure.metric)}>
        <span class="figure-label">{figure.label}</span>
        <!-- The final figure holds the space, so counting never moves its neighbors. -->
        <span class="figure-value ui-num">{#each [figure, moving[index]] as text, layer (layer)}<span>{text.value}{#if text.unit}<small>{text.unit}</small>{/if}</span>{/each}</span>
        {#if metric === figure.metric}<i class="mark" use:travel={'insights-figure'}></i>{/if}
      </button>
    {/each}
  </div>
{/if}

{#if !quiet || github}
  <ActivityChart daily={data.daily} {metric} kept={keptShare(data)} {github} {rangeText} />
{/if}

<!-- The line keeps its height, so switching figures moves nothing below it. -->
{#if !quiet}<div class="against">
  {#if metric === 'saved'}
    Compared with typing
    <Dropdown bind:open={speedOpen} closeSelector=".typing-speed">
      <span class="ui-dropdown typing-speed">
        <button type="button" class="typing-button" aria-expanded={speedOpen} aria-haspopup="dialog" onclick={() => (speedOpen = !speedOpen)}>
          {typing.wpm} words a minute<Icon name="chevronDown" size={13} />
        </button>
        {#if speedOpen}
          <div class="ui-dropdown-menu typing-panel" role="dialog" aria-label="Your typing speed" transition:menuPop>
            <div class="typing-head"><span>Your typing speed</span><b class="ui-num">{typing.wpm}</b></div>
            <input
              bind:this={slider}
              type="range"
              min={TYPING_MIN}
              max={TYPING_MAX}
              step="1"
              value={typing.wpm}
              style:--pct="{((typing.wpm - TYPING_MIN) / (TYPING_MAX - TYPING_MIN)) * 100}%"
              aria-label="Typing speed in words a minute"
              oninput={(event) => setTypingWpm(event.currentTarget.valueAsNumber)}
            />
          </div>
        {/if}
      </span>
    </Dropdown>
  {:else}{remark}{/if}
</div>{/if}

{#if !quiet}<OverviewDetails {data} {rows} {pricing} {placeName} {onopen} />{/if}

<style>
  .quiet { margin: 0 0 var(--s-8); color: var(--ink-mute); font-size: var(--fs-lead); }

  /* The numbers are the chart's switch, so there is no second set of labels to read. */
  .figures { display: flex; flex-wrap: wrap; gap: var(--s-2) 20px; margin: 0 calc(-1 * var(--s-3)) var(--s-6); }
  .figure { position: relative; display: grid; gap: 2px; margin: 0; padding: var(--s-2) var(--s-3) 10px; border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-mute); font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-press) var(--ui-ease-out); }
  .figure:active { transform: scale(0.98); }
  .mark { position: absolute; right: var(--s-3); bottom: 2px; left: var(--s-3); height: 2px; border-radius: 1px; background: var(--ink); }
  .figure-label { font-size: var(--fs-body); }
  .figure-value { display: grid; color: var(--ink); font-size: 34px; font-weight: 600; line-height: 1.15; letter-spacing: -0.025em; }
  .figure-value > span { grid-area: 1 / 1; white-space: nowrap; }
  .figure-value > span:first-child { visibility: hidden; }
  .figure-value small { margin-left: 5px; font-size: var(--fs-lead); font-weight: 500; letter-spacing: 0; }
  @media (hover: hover) { .figure:hover { background: var(--control-hover); } }
  .figure:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }

  .against { min-height: 24px; margin-top: var(--s-2); color: var(--ink-mute); font-size: var(--fs-small); }
  .typing-speed { display: inline-block; }
  .typing-button { display: inline-flex; align-items: center; gap: 3px; min-height: 24px; margin: 0 -4px; padding: 0 4px; border: 0; border-radius: var(--r-xs); background: transparent; color: var(--ink-soft); font: inherit; font-weight: 500; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { .typing-button:hover { background: var(--control-hover); color: var(--ink-strong); } }
  .typing-button[aria-expanded='true'] { background: var(--control-hover); color: var(--ink-strong); }
  .typing-button:focus-visible { outline: 2px solid var(--focus); outline-offset: 0; }
  .typing-panel { left: 0; right: auto; width: 240px; max-width: calc(100cqw - 8px); padding: var(--s-3) var(--s-4); }
  .typing-head { display: flex; align-items: baseline; justify-content: space-between; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 500; }
  .typing-head b { font-size: var(--fs-heading); font-weight: 600; }
  input { -webkit-appearance: none; appearance: none; display: block; width: 100%; height: 20px; margin: var(--s-2) 0 0; background: linear-gradient(to right, var(--accent) var(--pct), var(--line-strong) var(--pct)) center / 100% 4px no-repeat; border-radius: 2px; outline: none; cursor: pointer; }
  input::-webkit-slider-thumb { -webkit-appearance: none; appearance: none; width: 16px; height: 16px; border: 2px solid var(--accent); border-radius: 50%; background: var(--bg-elev); }
  input:focus-visible::-webkit-slider-thumb { outline: 2px solid var(--focus); outline-offset: 2px; }

  @container insights (max-width: 520px) {
    .figures { justify-content: space-between; gap: 0; margin-bottom: var(--s-5); }
    .figure-value { font-size: 24px; }
    .figure-value small { margin-left: 3px; font-size: var(--fs-small); }
    .against { position: relative; }
    .typing-speed.typing-speed { position: static; }
  }
  :global(.app[data-android='true']) .against { min-height: 40px; }
  :global(.app[data-android='true']) .typing-button { min-height: 40px; }
</style>
