<script lang="ts">
  import { untrack } from 'svelte';
  import { fmtPercent } from './analytics';
  import { fmtDay, fmtNumber, parseLocalDay } from './helpers';
  import { fmtFutureDay, nextMilestone, paceOf } from './story';
  import { localDay } from '../../localTime.svelte';
  import { MOTION_MS, motionMs, reducedMotionEnabled } from '../../motion';
  import { insightsSession } from './session.svelte';
  import type { InsightsPayload } from './types';

  let { data }: { data: InsightsPayload } = $props();

  const total = $derived(data.totals.total_words);
  const milestone = $derived(nextMilestone(total, data.streak_daily));

  function when(day: string | null): string {
    if (!day) return '';
    const date = parseLocalDay(day);
    if (Number.isNaN(date.getTime())) return '';
    return day.slice(0, 4) === localDay().slice(0, 4) ? fmtDay(day) : date.toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' });
  }

  const bests = $derived.by(() => {
    const rows: { label: string; value: string; detail: string }[] = [];
    const { best_day, longest, fastest } = data.records;
    const { current_days, longest_days, longest_ended_on } = data.streak;
    if (current_days > 1) rows.push({ label: 'Current streak', value: `${fmtNumber(current_days)} days`, detail: 'Today' });
    if (longest_days > 1) rows.push({ label: 'Longest streak', value: `${fmtNumber(longest_days)} days`, detail: when(longest_ended_on) });
    if (best_day) rows.push({ label: 'Biggest day', value: `${fmtNumber(best_day.words)} words`, detail: when(best_day.day) });
    if (longest) rows.push({ label: 'Longest dictation', value: `${fmtNumber(longest.words)} words`, detail: when(longest.day) });
    if (fastest) rows.push({ label: 'Fastest dictation', value: `${fmtNumber(paceOf(fastest.words, fastest.duration_ms) ?? 0)} wpm`, detail: when(fastest.day) });
    return rows;
  });

  /** The page opens at its top, with its name and the way back. Then it scrolls down to the row, only as far as needed. */
  function streakRow(node: HTMLElement, wanted: boolean) {
    if (!wanted) return;
    insightsSession.showStreak = false;
    const timer = setTimeout(() => {
      node.scrollIntoView({ block: 'nearest', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' });
      node.classList.add('lit');
    }, motionMs(MOTION_MS.panel));
    return { destroy: () => clearTimeout(timer) };
  }
</script>

<section class="block" aria-labelledby="total-h">
  <h2 id="total-h">All your words</h2>
  <p class="total ui-num">{fmtNumber(total)}</p>
  <div class="track" role="img" aria-label="{fmtPercent(milestone.progress)} of the way to {fmtNumber(milestone.next)} words"><span style:width="{milestone.progress * 100}%"></span></div>
  <p class="next">{fmtNumber(milestone.next)} next{#if milestone.daysAway !== null}, around {fmtFutureDay(milestone.daysAway)}{/if}</p>
</section>

{#if bests.length > 0}
  <section class="block" aria-labelledby="bests-h">
    <h2 id="bests-h">All-time bests</h2>
    <table class="rank-table">
      <tbody>
        {#each bests as best, index (best.label)}
          <tr use:streakRow={index === 0 && best.label.endsWith('streak') && untrack(() => insightsSession.showStreak)}><th scope="row">{best.label}</th><td class="num">{best.detail}</td><td class="num strong">{best.value}</td></tr>
        {/each}
      </tbody>
    </table>
  </section>
{/if}

<style>
  .total { margin: calc(-1 * var(--s-2)) 0 var(--s-4); color: var(--ink); font-size: 34px; font-weight: 600; line-height: 1.15; letter-spacing: -0.025em; overflow-wrap: anywhere; }
  .track { height: 6px; overflow: hidden; border-radius: var(--r-full); background: var(--paper-3); }
  .track span { display: block; height: 100%; min-width: 6px; border-radius: inherit; background: var(--voice); }
  /* The same light as a setting that search opened, reaching past the text like a row on Home. */
  tr { scroll-margin-block: 72px; }
  tr:global(.lit) { position: relative; isolation: isolate; }
  tr:global(.lit) th::before { content: ''; position: absolute; z-index: -1; inset: 0 -10px; border-radius: var(--r-sm); background: color-mix(in srgb, var(--voice) 16%, transparent); opacity: 0; animation: streak-lit 2200ms 420ms var(--ui-ease-out); pointer-events: none; }
  @keyframes streak-lit { 14%, 72% { opacity: 1; } }
  .next { margin: var(--s-2) 0 0; color: var(--ink-mute); font-size: var(--fs-small); }
</style>
