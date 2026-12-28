<script lang="ts">
  import { fmtNumber, parseLocalDay } from '../../views/insights/helpers';
  import { activityLabel, type GithubSnapshot } from '../../views/insights/github';

  /** The last half year of what Verenu read, so it is clear that it works and what it sees. */
  let { snapshot }: { snapshot: GithubSnapshot } = $props();

  const WEEKS = 26;
  const days = $derived.by(() => {
    const all = snapshot.daily;
    const last = all[all.length - 1];
    if (!last) return [];
    // Whole weeks from Sunday, so every row is one weekday. The current week ends where it is.
    return all.slice(-((WEEKS - 1) * 7 + parseLocalDay(last.day).getDay() + 1));
  });
  const most = $derived(Math.max(1, ...days.map((day) => day.commits ?? 0)));
  const total = $derived(days.reduce((sum, day) => sum + (day.commits ?? 0), 0));
  const level = (count: number | null) => (!count ? 0 : Math.min(4, Math.ceil((count / most) * 4)));

  const [CELL, STEP, ROUND] = [12, 15, 2.5];
  const weeks = $derived(Math.ceil(days.length / 7));
  const square = (index: number) => {
    const [x, y, side] = [Math.floor(index / 7) * STEP, (index % 7) * STEP, CELL - 2 * ROUND];
    const corner = (dx: number, dy: number) => `a${ROUND} ${ROUND} 0 0 1 ${dx} ${dy}`;
    return `M${x + ROUND} ${y}h${side}${corner(ROUND, ROUND)}v${side}${corner(-ROUND, ROUND)}h${-side}${corner(-ROUND, -ROUND)}v${-side}${corner(ROUND, -ROUND)}z`;
  };
  /** One path per shade: 182 separate squares are slow to draw in WebKit. */
  const shades = $derived([0, 1, 2, 3, 4].map((shade) => days.map((day, index) => (level(day.commits) === shade ? square(index) : '')).join('')));
  const summary = $derived(`${fmtNumber(total)} ${activityLabel(snapshot).toLowerCase()} in the last ${weeks} weeks`);
</script>

{#if days.length}
  <div class="strip">
    <svg viewBox="0 0 {weeks * STEP - 3} {7 * STEP - 3}" style:max-width="{weeks * STEP - 3}px" role="img" aria-label={summary}>
      {#each shades as d, shade (shade)}{#if d}<path data-shade={shade} {d} />{/if}{/each}
    </svg>
    <p>{summary}</p>
  </div>
{/if}

<style>
  .strip { padding-top: 12px; }
  svg { display: block; width: 100%; }
  path { fill: var(--paper-3); }
  [data-shade='1'] { fill: color-mix(in srgb, var(--voice) 30%, var(--paper-3)); }
  [data-shade='2'] { fill: color-mix(in srgb, var(--voice) 52%, var(--paper-3)); }
  [data-shade='3'] { fill: color-mix(in srgb, var(--voice) 76%, var(--paper-3)); }
  [data-shade='4'] { fill: var(--voice); }
  p { margin: 8px 0 0; color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.5; }
</style>
