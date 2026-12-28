<script lang="ts">
  import { phone } from '../../phone/phone.svelte';
  import { buildCalendar } from './calendar';
  import { follows } from './chartMotion.svelte';
  import ChartTooltip from './ChartTooltip.svelte';
  import { fmtDayLong, fmtNumber } from './helpers';
  import type { InsightsDay } from './types';

  let { daily, historyStartedOn, onweeks }: {
    daily: InsightsDay[];
    historyStartedOn: string | null;
    /** How many weeks fit, so the heading never promises more than is shown. */
    onweeks?: (weeks: number) => void;
  } = $props();

  const TOP = 20;
  const LEFT = 32;
  /** The smallest square, with its gap, that still reads as a day. */
  const MIN_STEP = 7.5;
  const LEVELS = [0, 1, 2, 3, 4] as const;

  let width = $state(860);
  let active = $state<number | null>(null);
  let last = $state<number | null>(null);
  const following = follows(() => active !== null);

  // The whole year wherever it fits, with smaller squares when it has to. A phone gets fewer weeks it can still tap.
  const weeks = $derived((width - LEFT) / 53 >= MIN_STEP ? 53 : Math.max(8, Math.floor((width - LEFT) / 14)));
  const GAP = $derived((width - LEFT) / weeks < 11 ? 2 : 3);
  const step = $derived(Math.min(19, (width - LEFT + GAP) / weeks));
  $effect(() => { onweeks?.(weeks); });
  const cell = $derived(step - GAP);
  const grid = $derived(buildCalendar(daily, weeks, historyStartedOn));
  const lastDay = $derived(Math.max(0, grid.days.findIndex((entry) => entry.day === daily[daily.length - 1]?.day)));
  const current = $derived(Math.min(active ?? last ?? lastDay, lastDay));
  const left = (i: number) => LEFT + Math.floor(i / 7) * step;
  const top = (i: number) => TOP + (i % 7) * step;
  const height = $derived(TOP + 7 * step - GAP);

  /** One path per shade. A year is 365 squares, and that many elements slow every page change. */
  const paths = $derived.by(() => {
    const shapes: Record<string, string> = {};
    const r = Math.min(3, cell / 4);
    const side = cell - 2 * r;
    grid.days.forEach((entry, i) => {
      const key = entry.level === null ? 'none' : String(entry.level);
      shapes[key] = (shapes[key] ?? '')
        + `M${(left(i) + r).toFixed(2)} ${top(i).toFixed(2)}h${side.toFixed(2)}q${r} 0 ${r} ${r}v${side.toFixed(2)}q0 ${r} ${-r} ${r}h${(-side).toFixed(2)}q${-r} 0 ${-r} ${-r}v${(-side).toFixed(2)}q0 ${-r} ${r} ${-r}z`;
    });
    return shapes;
  });

  /** The label hangs under the squares, clear of them and of the month names. A finger would hide it there. */
  const below = $derived(!phone.on);
  let tipWidth = $state(0);
  let legendWidth = $state(0);
  /** It shares that row with the legend, which steps aside when the label comes near. */
  const crowded = $derived(below && active !== null && Math.max(tipWidth, left(current) + (cell + tipWidth) / 2) > width - legendWidth - 12);

  const activeDays = $derived(grid.days.filter((entry) => entry.words > 0).length);
  const describe = (i: number) => {
    const entry = grid.days[i];
    if (entry.level === null) return `${fmtDayLong(entry.day)}: before your first dictation`;
    return `${fmtDayLong(entry.day)}: ${entry.words > 0 ? `${fmtNumber(entry.words)} words` : 'nothing dictated'}`;
  };

  function select(i: number) {
    active = Math.max(0, Math.min(lastDay, i));
    last = active;
  }

  function onpointer(event: PointerEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const week = Math.floor((event.clientX - rect.left - LEFT + GAP / 2) / step);
    const day = Math.floor((event.clientY - rect.top - TOP + GAP / 2) / step);
    const i = week * 7 + day;
    if (week < 0 || week >= weeks || day < 0 || day > 6 || i > lastDay) active = null;
    else select(i);
  }

  function onkeydown(event: KeyboardEvent) {
    const steps: Record<string, number> = {
      ArrowRight: current + 7, ArrowLeft: current - 7, ArrowDown: current + 1, ArrowUp: current - 1, Home: 0, End: lastDay,
    };
    const next = steps[event.key];
    if (next === undefined) return;
    event.preventDefault();
    if (next >= 0 && next <= lastDay) select(next);
  }
</script>

<div
  class="calendar"
  role="slider"
  tabindex="0"
  aria-label="Words by day, {weeks >= 52 ? 'the past year' : `the past ${weeks} weeks`}. {activeDays} active days. Left and right move by a week, up and down by a day."
  aria-valuemin={0}
  aria-valuemax={lastDay}
  aria-valuenow={current}
  aria-valuetext={describe(current)}
  bind:clientWidth={width}
  {onkeydown}
  onfocus={(event) => { if (active === null && event.currentTarget.matches(':focus-visible')) select(current); }}
  onblur={() => { active = null; }}
  onpointermove={onpointer}
  onpointerdown={onpointer}
  onpointerleave={(event) => { if (event.pointerType !== 'touch') active = null; }}
>
  <svg {width} {height} aria-hidden="true">
    {#each grid.months as month (month.week)}<text x={LEFT + month.week * step} y="10">{month.label}</text>{/each}
    {#each [[1, 'Mon'], [3, 'Wed'], [5, 'Fri']] as [row, name] (row)}<text x="0" y={TOP + Number(row) * step + cell / 2} dy="0.35em">{name}</text>{/each}
    {#if paths.none}<path class="none" d={paths.none} />{/if}
    {#each LEVELS as level (level)}{#if paths[level]}<path class="l{level}" d={paths[level]} />{/if}{/each}
  </svg>
  <i class="ring" class:on={active !== null} class:following={following.current} style:width="{cell + 3}px" style:height="{cell + 3}px" style:transform="translate3d({left(current) - 1.5}px, {top(current) - 1.5}px, 0)"></i>
  <ChartTooltip x={left(current) + cell / 2} y={below ? height : top(current)} {below} oneline={below} visible={active !== null} following={following.current} boundsWidth={width} bind:width={tipWidth}>
    <strong>{grid.days[current].words > 0 ? `${fmtNumber(grid.days[current].words)} words` : grid.days[current].level === null ? 'No history yet' : 'Nothing dictated'}</strong>
    <div>{fmtDayLong(grid.days[current].day)}</div>
  </ChartTooltip>
</div>
<p class="legend" class:crowded aria-hidden="true" bind:clientWidth={legendWidth}>Fewer words{#each LEVELS as level (level)}<i class="l{level}"></i>{/each}More</p>

<style>
  .calendar { position: relative; min-width: 0; touch-action: pan-y; }
  .calendar:focus { outline: none; }
  .calendar:focus-visible { outline: 2px solid var(--focus); outline-offset: 6px; border-radius: 4px; }
  svg { display: block; max-width: 100%; overflow: visible; }
  text { fill: var(--ink-mute); font-size: 11.5px; }
  .none { fill: var(--line-soft); }
  .l0 { fill: var(--paper-3); --shade: var(--paper-3); }
  .l1 { fill: var(--shade); --shade: color-mix(in srgb, var(--voice) 28%, var(--paper-3)); }
  .l2 { fill: var(--shade); --shade: color-mix(in srgb, var(--voice) 50%, var(--paper-3)); }
  .l3 { fill: var(--shade); --shade: color-mix(in srgb, var(--voice) 74%, var(--paper-3)); }
  .l4 { fill: var(--shade); --shade: var(--voice); }
  .ring { position: absolute; top: 0; left: 0; box-sizing: border-box; border: 1.5px solid var(--ink-strong); border-radius: 4px; opacity: 0; pointer-events: none; transition: opacity 120ms var(--ui-ease-out); }
  .ring.on { opacity: 1; }
  .ring.following { transition: opacity 120ms var(--ui-ease-out), transform 180ms var(--ui-ease-out); }
  @media (prefers-reduced-motion: reduce) { .ring.ring { transition: none; } }
  .legend { display: flex; align-items: center; justify-content: flex-end; gap: 3px; width: fit-content; margin: var(--s-3) 0 0 auto; color: var(--ink-mute); font-size: var(--fs-caption); transition: opacity 140ms var(--ui-ease-out) 200ms; }
  /* Gives way to the label at once, and fades back in after it has left. */
  .legend.crowded { opacity: 0; transition: none; }
  .legend i { width: 11px; height: 11px; border-radius: 3px; background: var(--shade); }
  .legend i:first-of-type { margin-left: 5px; }
  .legend i:last-of-type { margin-right: 5px; }
</style>
