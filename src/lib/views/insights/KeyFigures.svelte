<script lang="ts">
  import InfoTip from '../../components/InfoTip.svelte';
  import { activeDayCount } from './analytics';
  import { fmtNumber } from './helpers';
  import { typing } from './session.svelte';
  import type { InsightsPayload } from './types';

  let { data }: { data: InsightsPayload } = $props();

  const active = $derived(activeDayCount(data.daily));
  const faster = $derived(data.totals.avg_wpm / typing.wpm);
  const days = (n: number) => `${fmtNumber(n)} ${n === 1 ? 'day' : 'days'}`;
</script>

<dl class="key-figures">
  <div>
    <dt>Dictations</dt>
    <dd class="ui-num">{fmtNumber(data.totals.total_transcriptions)}<small>{data.totals.total_transcriptions === 1 ? `of ${fmtNumber(data.totals.words_in_range)} words` : `about ${fmtNumber(data.totals.avg_words_per_transcription)} words each`}</small></dd>
  </div>
  <div>
    <dt>Speaking pace</dt>
    <dd class="ui-num">{#if data.totals.avg_wpm > 0}{fmtNumber(data.totals.avg_wpm)}<small>{faster >= 1.05 ? `a minute, ${Number(faster.toFixed(1))}× typing` : 'words a minute'}</small>{:else}<small>Not measured yet</small>{/if}</dd>
  </div>
  <div>
    <dt>Days you dictated</dt>
    <dd class="ui-num">{fmtNumber(active)}<small>of {fmtNumber(data.daily.length)}</small></dd>
  </div>
  <div>
    <dt>Streak <InfoTip text="Days in a row with a dictation. An empty today does not break it yet." label="About streaks" /></dt>
    <dd class="ui-num">{days(data.streak.current_days)}{#if data.streak.longest_days > 1}<small>{data.streak.current_days > 0 && data.streak.current_days >= data.streak.longest_days ? 'your longest' : `longest ${fmtNumber(data.streak.longest_days)}`}</small>{/if}</dd>
  </div>
</dl>

<style>
  .key-figures { display: grid; grid-template-columns: repeat(4, minmax(0, auto)); justify-content: space-between; gap: var(--s-4) var(--s-6); margin: 0; padding: var(--s-4) var(--s-5); border-top: 1px solid var(--line-soft); }
  .key-figures > div { min-width: 0; }
  dt { display: flex; align-items: center; gap: 5px; color: var(--ink-mute); font-size: var(--fs-small); }
  dd { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 6px; margin: 2px 0 0; color: var(--ink-strong); font-size: var(--fs-heading); font-weight: 600; line-height: 1.4; }
  small { color: var(--ink-mute); font-size: var(--fs-small); font-weight: 400; letter-spacing: 0; }
  @container insights (max-width: 760px) { .key-figures { grid-template-columns: repeat(2, minmax(0, 1fr)); justify-content: stretch; } }
  @container insights (max-width: 520px) { .key-figures { padding: var(--s-4); } }
</style>
