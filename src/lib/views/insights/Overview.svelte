<script lang="ts">
  import { fly } from 'svelte/transition';
  import { expoOut } from 'svelte/easing';
  import Dropdown from '../../components/Dropdown.svelte';
  import Icon from '../../components/Icon.svelte';
  import { MOTION_MS, motionMs } from '../../motion';
  import ActivityChart from './ActivityChart.svelte';
  import type { GithubSnapshot } from './github';
  import { fmtDayLong, fmtNumber } from './helpers';
  import type { InsightsRow } from './overview';
  import { setTypingWpm, typing, TYPING_MAX, TYPING_MIN } from './session.svelte';
  import { fmtSpokenDuration, keptShare, savedAgainstTyping, type ChartMetric, type InsightsTab } from './story';
  import type { InsightsPayload } from './types';

  let { data, metric, rows, github = null, rangeText, onmetric, onopen }: {
    data: InsightsPayload;
    metric: ChartMetric;
    rows: InsightsRow[];
    github?: GithubSnapshot | null;
    rangeText: string;
    onmetric: (metric: ChartMetric) => void;
    onopen: (tab: InsightsTab) => void;
  } = $props();

  let speedOpen = $state(false);
  let slider = $state<HTMLInputElement | null>(null);
  $effect(() => { if (speedOpen) slider?.focus(); });

  const saved = $derived(fmtSpokenDuration(savedAgainstTyping(data, typing.wpm)).split(' '));
  const figures = $derived<{ metric: ChartMetric; label: string; value: string; unit: string }[]>([
    { metric: 'words', label: 'Words', value: fmtNumber(data.totals.words_in_range), unit: '' },
    { metric: 'saved', label: 'Time saved', value: saved[0], unit: saved[1] },
    { metric: 'pace', label: 'Pace', value: data.totals.avg_wpm > 0 ? fmtNumber(data.totals.avg_wpm) : '–', unit: data.totals.avg_wpm > 0 ? 'wpm' : '' },
  ]);
  const quiet = $derived(data.totals.total_transcriptions === 0);
  const lastActive = $derived([...data.streak_daily].reverse().find((day) => day.words > 0));
</script>

{#if quiet}
  <p class="quiet">Nothing dictated in {rangeText}.{#if lastActive}{' '}The last time was {fmtDayLong(lastActive.day)}.{/if}</p>
{:else}
  <div class="figures" role="group" aria-label="Show in chart">
    {#each figures as figure (figure.metric)}
      <button type="button" class="figure" aria-pressed={metric === figure.metric} onclick={() => onmetric(figure.metric)}>
        <span class="figure-label">{figure.label}</span>
        <span class="figure-value ui-num">{figure.value}{#if figure.unit}<small>{figure.unit}</small>{/if}</span>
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
          <div class="ui-dropdown-menu typing-panel" role="dialog" aria-label="Your typing speed" in:fly={{ y: 5, duration: motionMs(MOTION_MS.fast), easing: expoOut }} out:fly={{ y: 3, duration: motionMs(110), easing: expoOut }}>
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
  {/if}
</div>{/if}

<ul class="rows">
  {#each rows as row (row.tab)}
    <li>
      <button type="button" data-insight={row.tab} onclick={() => onopen(row.tab)}>
        <span class="row-label">{row.label}</span>
        <span class="row-value" title={row.value}>{row.value}</span>
        <Icon name="chevronRight" size={15} />
      </button>
    </li>
  {/each}
</ul>

<style>
  .quiet { margin: 0 0 var(--s-8); color: var(--ink-mute); font-size: var(--fs-lead); }

  /* The numbers are the chart's switch, so there is no second set of labels to read. */
  .figures { display: flex; flex-wrap: wrap; gap: var(--s-2) 20px; margin: 0 calc(-1 * var(--s-3)) var(--s-6); }
  .figure { position: relative; display: grid; gap: 2px; margin: 0; padding: var(--s-2) var(--s-3) 10px; border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-mute); font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  .figure::after { content: ''; position: absolute; right: var(--s-3); bottom: 2px; left: var(--s-3); height: 2px; border-radius: 1px; background: var(--ink); opacity: 0; transition: opacity var(--ui-duration-fast) var(--ui-ease-out); }
  .figure[aria-pressed='true']::after { opacity: 1; }
  .figure-label { font-size: var(--fs-body); }
  .figure-value { color: var(--ink); font-size: 34px; font-weight: 600; line-height: 1.15; letter-spacing: -0.025em; }
  .figure-value small { margin-left: 5px; font-size: var(--fs-lead); font-weight: 500; letter-spacing: 0; }
  @media (hover: hover) { .figure:hover { background: var(--control-hover); } }
  .figure:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }

  .rows { margin: var(--s-4) 0 0; padding: 0; list-style: none; }
  .rows li + li { border-top: 1px solid var(--line-soft); }
  .rows button { display: flex; align-items: center; gap: var(--s-3); width: calc(100% + 2 * var(--s-3)); min-height: 48px; margin: 0 calc(-1 * var(--s-3)); padding: 0 var(--s-3); border: 0; border-radius: var(--r-sm); background: transparent; color: var(--ink-faint); font: inherit; font-size: var(--fs-body); text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out); }
  @media (hover: hover) { .rows button:hover { background: var(--control-hover); } }
  .rows button:active { background: var(--control-active); }
  .rows button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .row-label { flex: 0 0 auto; color: var(--ink-strong); font-weight: 500; }
  .row-value { flex: 1 1 auto; min-width: 0; overflow: hidden; color: var(--ink-mute); text-align: right; text-overflow: ellipsis; white-space: nowrap; font-variant-numeric: tabular-nums; }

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
    .rows button { min-height: 52px; }
    .against { position: relative; }
    .typing-speed.typing-speed { position: static; }
  }
  :global(.app[data-android='true']) .against { min-height: 40px; }
  :global(.app[data-android='true']) .typing-button { min-height: 40px; }
</style>
