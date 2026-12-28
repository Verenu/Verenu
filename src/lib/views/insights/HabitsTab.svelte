<script lang="ts">
  import { activeDayCount, peakWeekday, weekdayStats, WEEKDAY_LONG } from './analytics';
  import { fmtHour } from './helpers';
  import HoursChart from './HoursChart.svelte';
  import Records from './Records.svelte';
  import { peakHour } from './story';
  import type { InsightsPayload } from './types';
  import WeekdayChart from './WeekdayChart.svelte';
  import YearCalendar from './YearCalendar.svelte';

  let { data }: { data: InsightsPayload } = $props();

  const active = $derived(activeDayCount(data.daily));
  const hour = $derived(active >= 3 ? peakHour(data.hourly) : null);
  let weeks = $state(53);
  const weekday = $derived(active >= 3 ? peakWeekday(weekdayStats(data.daily)) : null);
</script>

<div class="pair">
  <section class="block" aria-labelledby="hours-h">
    <h2 id="hours-h">{hour ? `You talk most around ${fmtHour(hour.hour)}` : 'Time of day'}</h2>
    <HoursChart hourly={data.hourly} />
  </section>
  <section class="block" aria-labelledby="weekdays-h">
    <h2 id="weekdays-h">{weekday ? `You talk most on ${WEEKDAY_LONG[weekday.weekday]}s` : 'Day of the week'}</h2>
    <WeekdayChart daily={data.daily} />
  </section>
</div>

<section class="block" aria-labelledby="calendar-h">
  <h2 id="calendar-h">{weeks >= 52 ? 'Your year' : `Your last ${weeks} weeks`}</h2>
  <YearCalendar daily={data.streak_daily} historyStartedOn={data.history_started_on} onweeks={(shown) => { weeks = shown; }} />
</section>

<Records {data} />
