<script lang="ts">
  import { untrack } from 'svelte';
  import { Tween } from 'svelte/motion';
  import { quartOut } from 'svelte/easing';
  import { reducedMotionEnabled } from '../../motion';
  import { preloadPage } from '../../navigation.svelte';
  import { appStore } from '../../stores';
  import { insightsSession } from '../insights/session.svelte';
  import type { Stats } from './helpers';

  /** `loaded` is false until the first read, so the numbers know where they start from. */
  let { stats, loaded = true }: { stats: Stats; loaded?: boolean } = $props();

  const today = $derived(stats.words_today === undefined ? 'Every word you have dictated' : `${stats.words_today.toLocaleString()} today`);
  const wpm = $derived(Math.round(stats.avg_wpm) || 0);

  // Remembered figures are there at once. Read for the first time, they count up once.
  const known = untrack(() => loaded);
  const total = new Tween(untrack(() => (known ? stats.total_words : 0)), { easing: quartOut });
  const pace = new Tween(untrack(() => (known ? wpm : 0)), { easing: quartOut });
  const streak = new Tween(untrack(() => (known ? stats.day_streak : 0)), { easing: quartOut });

  let gained = $state<{ words: number } | null>(null);
  let last = known ? untrack(() => stats.total_words) : null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    if (!loaded) return;
    const [words, speed, days] = [stats.total_words, wpm, stats.day_streak];
    untrack(() => {
      const duration = reducedMotionEnabled() ? 0 : last === null ? 900 : 520;
      void total.set(words, { duration });
      void pace.set(speed, { duration });
      void streak.set(days, { duration });
      if (last !== null && words > last) {
        gained = { words: words - last };
        clearTimeout(timer);
        timer = setTimeout(() => (gained = null), 1800);
      }
      last = words;
    });
  });
  $effect(() => () => clearTimeout(timer));

  /** Opens the part of Insights that explains a figure. These cover all time and every group, so Insights does too. */
  function openInsight(figure: 'words' | 'pace' | 'streak') {
    Object.assign(insightsSession, figure === 'streak' ? { tab: 'habits' } : { tab: null, metric: figure }, { range: 0, contextId: null, showStreak: figure === 'streak', fromHome: true });
    appStore.currentPage = 'insights';
  }
</script>

{#snippet stat(shown: number, final: number, label: string, about: string, open: () => void, gain = '')}
  {@const text = final.toLocaleString()}
  <button type="button" class="stat-line" title={about} aria-label="{text} {label}. Open in Insights" onclick={open} onpointerenter={() => preloadPage('insights')} onfocus={() => preloadPage('insights')}>
    <!-- The final number holds the space, so counting never moves its neighbors. -->
    <span class="stat-num ui-num" data-final={text}><span>{Math.round(shown).toLocaleString()}</span></span>
    <span class="stat-label">{label}</span>
    {#if gain}{#key gained}<span class="gain ui-num" aria-hidden="true">{gain}</span>{/key}{/if}
  </button>
{/snippet}

<div class="stat-card" role="group" aria-label="Your dictation so far">
  {@render stat(total.current, stats.total_words, 'total all-time words', today, () => openInsight('words'), gained ? `+${gained.words.toLocaleString()}` : '')}
  {@render stat(pace.current, wpm, 'wpm', 'Your average speed, in words per minute', () => openInsight('pace'))}
  {@render stat(streak.current, stats.day_streak, 'day streak', 'Days in a row with at least one dictation', () => openInsight('streak'))}
</div>

<style>
  /* The space inside each button hangs over the column's edge, so the figures line up with the page. */
  .stat-card { display: flex; gap: 6px; margin: -8px -11px -7px; }
  .stat-line { position: relative; display: flex; flex-direction: column; gap: 5px; min-width: 0; padding: 8px 11px 7px; border: 0; border-radius: var(--r-sm); background: none; font: inherit; text-align: left; cursor: pointer; transition: background-color var(--ui-duration-fast) var(--ui-ease-out), transform var(--ui-duration-press) var(--ui-ease-out); }
  .stat-line:active { transform: scale(0.97); }
  .stat-line:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  @media (hover: hover) {
    .stat-line:hover { background: var(--control-hover); }
    .stat-line:hover .stat-label { color: var(--ink-soft); }
  }
  .stat-num { display: grid; margin: 0; color: var(--ink); font-size: 20px; font-weight: 600; letter-spacing: -0.02em; line-height: 1; }
  .stat-num::before { content: attr(data-final); visibility: hidden; }
  .stat-num::before, .stat-num > span { grid-area: 1 / 1; }
  .stat-label { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.2; white-space: nowrap; transition: color var(--ui-duration-fast) var(--ui-ease-out); }
  /* What the last dictation added, next to the number it went into. */
  .gain { position: absolute; bottom: calc(100% - 7px); left: 11px; color: var(--voice-ink, var(--voice)); font-size: var(--fs-small); font-weight: 600; line-height: 1.2; pointer-events: none; animation: gain 1800ms var(--ui-ease-out) both; }
  @keyframes gain { 0% { opacity: 0; transform: translateY(14px); } 16%, 70% { opacity: 1; transform: none; } 100% { opacity: 0; transform: translateY(-4px); } }
  @media (prefers-reduced-motion: reduce) { .gain { animation-name: gain-still; } }
  @keyframes gain-still { 0%, 100% { opacity: 0; } 16%, 70% { opacity: 1; } }
</style>
