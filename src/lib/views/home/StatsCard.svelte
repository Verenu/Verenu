<script lang="ts">
  import type { Stats } from './helpers';

  let { stats }: { stats: Stats } = $props();

  const today = $derived(stats.words_today === undefined ? 'Every word you have dictated' : `${stats.words_today.toLocaleString()} today`);
</script>

<dl class="stat-card">
  <div class="stat-line" title={today}>
    <dt class="stat-label">total words</dt>
    <dd class="stat-num ui-num">{stats.total_words.toLocaleString()}</dd>
  </div>
  <div class="stat-line" title="Your average speed, in words per minute">
    <dt class="stat-label">wpm</dt>
    <dd class="stat-num ui-num">{Math.round(stats.avg_wpm) || '0'}</dd>
  </div>
  <div class="stat-line" title="Days in a row with at least one dictation">
    <dt class="stat-label">day streak</dt>
    <dd class="stat-num ui-num">{stats.day_streak}</dd>
  </div>
</dl>

<style>
  .stat-card { display: flex; gap: 28px; margin: 0; }
  .stat-line { display: flex; flex-direction: column-reverse; gap: 5px; min-width: 0; }
  .stat-num { margin: 0; color: var(--ink); font-size: 20px; font-weight: 600; letter-spacing: -0.02em; line-height: 1; }
  .stat-label { color: var(--ink-mute); font-size: var(--fs-small); line-height: 1.2; white-space: nowrap; }
</style>
