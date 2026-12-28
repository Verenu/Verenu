<script lang="ts">
  import { untrack } from 'svelte';
  import { Tween } from 'svelte/motion';
  import { quartOut } from 'svelte/easing';
  import { reducedMotionEnabled } from '../../motion';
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
</script>

<dl class="stat-card">
  <div class="stat-line" title={today}>
    <dt class="stat-label">total all-time words</dt>
    <dd class="stat-num ui-num" data-final={stats.total_words.toLocaleString()}><span>{Math.round(total.current).toLocaleString()}</span></dd>
    {#if gained}{#key gained}<span class="gain ui-num" aria-hidden="true">+{gained.words.toLocaleString()}</span>{/key}{/if}
  </div>
  <div class="stat-line" title="Your average speed, in words per minute">
    <dt class="stat-label">wpm</dt>
    <dd class="stat-num ui-num" data-final={wpm.toLocaleString()}><span>{Math.round(pace.current).toLocaleString()}</span></dd>
  </div>
  <div class="stat-line" title="Days in a row with at least one dictation">
    <dt class="stat-label">day streak</dt>
    <dd class="stat-num ui-num" data-final={stats.day_streak.toLocaleString()}><span>{Math.round(streak.current).toLocaleString()}</span></dd>
  </div>
</dl>

<style>
  .stat-card { display: flex; gap: 28px; margin: 0; }
  .stat-line { position: relative; display: flex; flex-direction: column-reverse; gap: 5px; min-width: 0; }
  .stat-num { display: grid; margin: 0; color: var(--ink); font-size: 20px; font-weight: 600; letter-spacing: -0.02em; line-height: 1; }
  /* The final number holds the space, so counting never moves its neighbors. */
  .stat-num::before { content: attr(data-final); visibility: hidden; }
  .stat-num::before, .stat-num > span { grid-area: 1 / 1; }
  .stat-label { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.2; white-space: nowrap; }
  /* What the last dictation added, next to the number it went into. */
  .gain { position: absolute; bottom: calc(100% + 1px); left: 0; color: var(--voice); font-size: var(--fs-small); font-weight: 600; line-height: 1.2; pointer-events: none; animation: gain 1800ms var(--ui-ease-out) both; }
  @keyframes gain { 0% { opacity: 0; transform: translateY(14px); } 16%, 70% { opacity: 1; transform: none; } 100% { opacity: 0; transform: translateY(-4px); } }
  @media (prefers-reduced-motion: reduce) { .gain { animation-name: gain-still; } }
  @keyframes gain-still { 0%, 100% { opacity: 0; } 16%, 70% { opacity: 1; } }
</style>
