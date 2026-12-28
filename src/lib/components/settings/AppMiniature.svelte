<script lang="ts">
  import { icons } from '../../icons';
  import { isAndroid } from '../../platform';
  import { barPath } from '../../views/insights/story';

  /**
   * Insights drawn small with the theme's own tokens, so a card shows every kind of color a theme sets. One picture for
   * Mode and for themes. It is an SVG because that scales as one still image in every engine: a scene laid out in HTML
   * and shrunk with a computed `scale()` came out tiny and off its corner in the WebKitGTK the AppImage ships.
   */
  const WIDTH = isAndroid ? 300 : 400;
  const HEIGHT = isAndroid ? 210 : 236;
  const SIDE = isAndroid ? 0 : 124;
  const LEFT = SIDE + 20;
  const rows: { label: string; icon: keyof typeof icons; y: number }[] = [
    { label: 'Home', icon: 'home', y: 48 },
    { label: 'Insights', icon: 'chart', y: 81 },
    { label: 'Code', icon: 'code', y: 132 },
  ];

  const days = [32, 26, 54, 69, 78, 72, 81, 40, 35, 68, 84, 92];
  const step = (WIDTH - LEFT - 20) / days.length;
  // All bars as one shape, so the chart is one element. Drawn by the real chart's own rule.
  const bars = days.map((value, index) => {
    const height = value * 1.12;
    return barPath(Number((LEFT + index * step).toFixed(1)), Number((HEIGHT - height).toFixed(1)), Number((step * 0.72).toFixed(1)), Number(height.toFixed(1)));
  }).join('');

  // The pill as it looks while someone talks.
  const pill = { width: 78, height: 26, x: SIDE + (WIDTH - SIDE - 78) / 2, y: HEIGHT - 42 };
  const voice = [5, 9, 14, 8, 12, 16, 10, 6, 11, 7, 4].map((height, index) =>
    `M${(pill.x + 14 + index * 5).toFixed(1)} ${pill.y + 13 - height / 2}v${height}`).join('');
</script>

<svg class="mini" viewBox="0 0 {WIDTH} {HEIGHT}" aria-hidden="true">
  <rect class="paper" width={WIDTH} height={HEIGHT} />
  {#if !isAndroid}
    <rect class="side" width={SIDE} height={HEIGHT} />
    <path class="line" d="M{SIDE - 0.5} 0v{HEIGHT}" />
    <svg class="logo" x="15" y="16" width="20" height="17" viewBox="0 0 254 208">
      <path d="M19 157v32M73 87v102M127 19v170M181 107v82M235 165v24" />
    </svg>
    <text class="brand" x="42" y="30">Verenu</text>
    {#each rows as row (row.label)}
      {@const active = row.icon === 'chart'}
      {#if active}<rect class="active" x="7" y={row.y} width={SIDE - 15} height="30" rx="7" />{/if}
      <svg class="icon" class:on={active} x="17" y={row.y + 7} width="16" height="16" viewBox="0 0 24 24">{@html icons[row.icon]}</svg>
      <text class="row" class:on={active} x="42" y={row.y + 19.5}>{row.label}</text>
    {/each}
  {/if}
  <text class="title" x={LEFT} y="40">Insights</text>
  <text class="number" x={LEFT} y="76">59,570</text>
  <text class="caption" x={LEFT} y="94">words</text>
  <path class="bars" class:hue={isAndroid} d={bars} />
  <rect class="pill" x={pill.x} y={pill.y} width={pill.width} height={pill.height} rx={pill.height / 2} />
  <path class="voice" d={voice} />
</svg>

<style>
  .mini { display: block; width: 100%; height: auto; font-family: var(--sans); pointer-events: none; user-select: none; }
  .paper { fill: var(--paper); }
  .side { fill: var(--sidebar-bg); }
  .line { stroke: var(--line); }
  .active { fill: var(--control-active); }
  .logo path { stroke: var(--accent); stroke-width: 38; stroke-linecap: round; }
  .icon { fill: none; stroke: var(--ink-mute); stroke-width: 1.9; stroke-linecap: round; stroke-linejoin: round; }
  .icon.on { stroke: var(--ink); }
  .brand { fill: var(--ink); font-family: var(--serif); font-size: 17px; font-weight: 500; letter-spacing: -0.02em; }
  .row { fill: var(--ink-soft); font-size: 13px; font-weight: 500; }
  .row.on { fill: var(--ink); font-weight: 600; }
  .title { fill: var(--ink); font-size: 20px; font-weight: 650; letter-spacing: -0.02em; }
  .number { fill: var(--ink); font-size: 26px; font-weight: 650; letter-spacing: -0.03em; }
  .caption { fill: var(--ink-mute); font-size: 12px; }
  /* What the charts use, see ui.css. A card sets its own accent, so it asks for that directly. */
  .bars { fill: var(--live); }
  .bars.hue { fill: var(--voice); }
  .pill { fill: var(--pill-bg); stroke: var(--pill-line); }
  .voice { fill: none; stroke: var(--pill-bar); stroke-width: 2.4; stroke-linecap: round; }
</style>
