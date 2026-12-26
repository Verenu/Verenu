<script lang="ts">
  import type { Stats } from './helpers';

  /** `today` is null when no loaded row can tell, for example when history is not kept. */
  let { stats, today }: { stats: Stats; today: { words: number; partial: boolean } | null } = $props();

  const total = $derived(`${stats.total_words.toLocaleString()} words in total`);
</script>

<dl class="stat-card">
  <div class="stat-line" title={total}>
    <dt class="stat-label">{today ? 'words today' : 'total words'}</dt>
    <dd class="stat-num ui-num">{(today ? today.words : stats.total_words).toLocaleString()}{today?.partial ? '+' : ''}</dd>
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
