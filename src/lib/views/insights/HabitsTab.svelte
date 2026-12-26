<script lang="ts">
  import Icon from '../../components/Icon.svelte';
  import type { icons } from '../../icons';
  import { peakWeekday, weekdayStats, weekendShare, activeDayCount, fmtPercent, WEEKDAY_LONG } from './analytics';
  import { fmtDay, fmtDuration, fmtHour, fmtNumber, parseLocalDay } from './helpers';
  import HoursChart from './HoursChart.svelte';
  import { fmtFutureDay, nextMilestone, novelsOf, paceOf, peakHour } from './story';
  import type { InsightsPayload } from './types';
  import WeekdayChart from './WeekdayChart.svelte';
  import YearCalendar from './YearCalendar.svelte';

  let { data }: { data: InsightsPayload } = $props();

  const stats = $derived(weekdayStats(data.daily));
  const active = $derived(activeDayCount(data.daily));
  const hour = $derived(active >= 3 ? peakHour(data.hourly) : null);
  const weekday = $derived(active >= 3 ? peakWeekday(stats) : null);
  const weekend = $derived(active >= 5 ? weekendShare(stats) : null);
  const total = $derived(data.totals.total_words);
  const milestone = $derived(nextMilestone(total, data.streak_daily));
  const novels = $derived(novelsOf(total));

  function when(day: string | null): string {
    if (!day) return '';
    const date = parseLocalDay(day);
    if (Number.isNaN(date.getTime())) return '';
    return date.getFullYear() === new Date().getFullYear() ? fmtDay(day) : date.toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' });
  }

  interface Best { icon: keyof typeof icons; label: string; value: string; detail: string }
  const bests = $derived.by((): Best[] => {
    const rows: Best[] = [];
    const { best_day, longest, fastest } = data.records;
    if (best_day) rows.push({ icon: 'trophy', label: 'Most words in a day', value: `${fmtNumber(best_day.words)} words`, detail: when(best_day.day) });
    if (longest) rows.push({ icon: 'mic', label: 'Longest dictation', value: `${fmtNumber(longest.words)} words`, detail: `${fmtDuration(longest.duration_ms)}, ${when(longest.day)}` });
    if (fastest) rows.push({ icon: 'gauge', label: 'Fastest dictation', value: `${fmtNumber(paceOf(fastest.words, fastest.duration_ms) ?? 0)} words a minute`, detail: when(fastest.day) });
    if (data.streak.longest_days > 1) {
      rows.push({ icon: 'flame', label: 'Longest streak', value: `${fmtNumber(data.streak.longest_days)} days`, detail: `${when(data.streak.longest_started_on)} to ${when(data.streak.longest_ended_on)}` });
    }
    return rows;
  });
</script>

<div class="ui-card split">
  <section aria-labelledby="hours-h">
    <h2 class="ui-group-title" id="hours-h">{hour ? `You talk most around ${fmtHour(hour.hour)}` : 'When you talk'}</h2>
    <p class="ui-group-desc">Words by hour of the day.</p>
    <div class="chart"><HoursChart hourly={data.hourly} /></div>
  </section>
  <section aria-labelledby="weekdays-h">
    <h2 class="ui-group-title" id="weekdays-h">{weekday ? `You talk most on ${WEEKDAY_LONG[weekday.weekday]}s` : 'Across the week'}</h2>
    <p class="ui-group-desc">Average words a day.{#if weekend !== null}{' '}{fmtPercent(weekend)} of your words fall on weekends.{/if}</p>
    <div class="chart"><WeekdayChart daily={data.daily} /></div>
  </section>
</div>

<section class="ui-card pad" aria-labelledby="calendar-h">
  <div class="head">
    <h2 class="ui-group-title" id="calendar-h">Your year, day by day</h2>
    <p class="ui-group-desc">{fmtNumber(data.streak.active_days)} {data.streak.active_days === 1 ? 'day' : 'days'} with a dictation since you started.</p>
  </div>
  <YearCalendar daily={data.streak_daily} historyStartedOn={data.history_started_on} />
</section>

<div class="ui-card split even">
  <section aria-labelledby="bests-h">
    <h2 class="ui-group-title" id="bests-h">Personal bests</h2>
    <p class="ui-group-desc">All time.</p>
    <dl class="bests">
      {#each bests as best (best.label)}
        <div>
          <span class="best-icon"><Icon name={best.icon} size={16} /></span>
          <dt>{best.label}<small>{best.detail}</small></dt>
          <dd class="ui-num">{best.value}</dd>
        </div>
      {:else}
        <p class="note">Your bests show up after the first few dictations.</p>
      {/each}
    </dl>
  </section>
  <section aria-labelledby="total-h">
    <h2 class="ui-group-title" id="total-h">All your words</h2>
    <p class="ui-group-desc">{data.context_id === null ? 'Since you started with Verenu.' : 'In this context group, all time.'}</p>
    <p class="total ui-num">{fmtNumber(total)}</p>
    {#if novels}<p class="note">As much text as {novels}.</p>{/if}
    <div class="milestone">
      <div class="milestone-track" role="img" aria-label="{fmtPercent(milestone.progress)} of the way from {fmtNumber(milestone.previous)} to {fmtNumber(milestone.next)} words">
        <span style:width="{(milestone.progress) * 100}%"></span>
      </div>
      <p><span>{fmtNumber(milestone.previous)}</span><span>{fmtNumber(milestone.next)}</span></p>
    </div>
    <p class="note">
      {fmtNumber(milestone.next - total)} words to go.
      {#if milestone.daysAway !== null}At the pace of your last 30 days, you get there around {fmtFutureDay(milestone.daysAway)}.{/if}
    </p>
  </section>
</div>

<style>
  .pad { padding: var(--s-4) var(--s-5); }
  .head { margin-bottom: var(--s-4); }
  .split { display: grid; grid-template-columns: minmax(0, 1.7fr) minmax(0, 1fr); }
  .split.even { grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr); }
  .split > section { min-width: 0; padding: var(--s-4) var(--s-5); }
  .split > section + section { border-left: 1px solid var(--line-soft); }
  .chart { margin-top: var(--s-5); }
  .bests { margin: var(--s-2) 0 0; }
  .bests > div { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; align-items: center; gap: var(--s-3); padding: 9px 0; }
  .bests > div + div { border-top: 1px solid var(--line-soft); }
  .best-icon { color: var(--ink-mute); }
  dt { color: var(--ink-strong); font-size: var(--fs-body); }
  dt small { display: block; color: var(--ink-mute); font-size: var(--fs-small); }
  dd { margin: 0; color: var(--ink-strong); font-size: var(--fs-body); font-weight: 600; text-align: right; }
  .total { margin: var(--s-3) 0 0; color: var(--ink); font-size: var(--fs-display); font-weight: 600; line-height: 1.15; overflow-wrap: anywhere; }
  .note { margin: 2px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; text-wrap: pretty; }
  .milestone { margin: var(--s-5) 0 var(--s-2); }
  .milestone-track { height: 8px; overflow: hidden; border-radius: var(--r-full); background: var(--paper-3); }
  .milestone-track span { display: block; height: 100%; background: var(--voice); }
  .milestone p { display: flex; justify-content: space-between; margin: 5px 0 0; color: var(--ink-mute); font-size: var(--fs-caption); font-variant-numeric: tabular-nums; }
  @container insights (max-width: 760px) {
    .split, .split.even { grid-template-columns: minmax(0, 1fr); }
    .split > section + section { border-top: 1px solid var(--line-soft); border-left: 0; }
  }
  @container insights (max-width: 520px) { .pad, .split > section { padding: var(--s-4); } .bests > div { gap: var(--s-2) var(--s-3); } }
</style>
