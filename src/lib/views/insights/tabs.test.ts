import { render } from 'svelte/server';
import { beforeEach, describe, expect, it } from 'vitest';
import type { Context } from '../../stores';
import ActivityChart from './ActivityChart.svelte';
import type { GithubSnapshot } from './github';
import HabitsTab from './HabitsTab.svelte';
import Overview from './Overview.svelte';
import { modelRows, money, overviewRows } from './overview';
import PlacesTab from './PlacesTab.svelte';
import { cachedInsights, forgetInsights, historyChanges, rememberInsights, resetInsightsSessionForTests } from './session.svelte';
import { EMPTY_INSIGHTS, type InsightsPayload } from './types';
import WordsTab from './WordsTab.svelte';

const day = (d: string, words: number) => ({ day: d, words, transcriptions: words ? 1 : 0, speaking_ms: words * 400 });
// 2026-11-02 is a Monday.
const week = ['2026-11-02', '2026-11-03', '2026-11-04', '2026-11-05', '2026-11-06', '2026-11-07', '2026-11-08'];
const payload = (patch: Partial<InsightsPayload>): InsightsPayload => ({ ...EMPTY_INSIGHTS, ...patch });
const totals = (patch: Partial<InsightsPayload['totals']>) => ({ ...EMPTY_INSIGHTS.totals, ...patch });
/** Rendered text with the tags and Svelte's markers taken out. */
const text = (body: string) => body.replace(/<!--.*?-->/g, '').replace(/<style[\s\S]*?<\/style>/g, '').replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ');

describe('HabitsTab', () => {
  it('claims no habit from a single day', () => {
    const hourly = new Array(24).fill(0);
    hourly[9] = 12;
    const body = text(render(HabitsTab, { props: { data: payload({ hourly, daily: week.map((d, i) => day(d, i === 6 ? 12 : 0)) }) } }).body);
    expect(body).not.toContain('You talk most');
  });

  it('names the busiest hour and weekday with enough days', () => {
    const hourly = new Array(24).fill(0);
    hourly[21] = 500;
    const body = text(render(HabitsTab, { props: { data: payload({ hourly, daily: week.map((d, i) => day(d, [100, 400, 50, 50, 50, 0, 0][i])) }) } }).body);
    expect(body).toContain('You talk most around 9 PM');
    expect(body).toContain('You talk most on Tuesdays');
  });
});

describe('Overview', () => {
  it('opens with three figures and one part per detail screen', () => {
    const data = payload({ totals: totals({ words_in_range: 1_284, total_words: 1_284, total_transcriptions: 7, total_speaking_ms: 9 * 60_000 }), daily: week.map((d) => day(d, 180)), speed: { ...EMPTY_INSIGHTS.speed, measured: 7, median_ms: 1_400, waits: [0, 0, 7] } });
    const rows = overviewRows(data, null, (name) => name);
    const body = text(render(Overview, { props: { data, metric: 'words', rows, rangeText: 'the last 7 days', placeName: (name: string) => name, onmetric: () => {}, onopen: () => {} } }).body);
    for (const part of ['Words 1,284', 'Time saved', 'Pace', 'Your habits', 'Apps and sites', 'Your words', 'Speed and cost', 'Usual wait 1.4 s']) expect(body).toContain(part);
  });

  it('answers each line only when there is something to say', () => {
    const rows = (patch: Partial<InsightsPayload>) => Object.fromEntries(overviewRows(payload(patch), null, (name) => name).map((row) => [row.tab, row.value]));
    expect(Object.values(rows({}))).toEqual(['', '', '', '']);
    const place = { name: 'code', kind: 'app' as const, words: 900, transcriptions: 9, speaking_ms: 1, prev_words: 300 };
    expect(rows({ places: { top: [place], count: 1, dictations: 9, unknown: 0, prev_comparable: true }, speed: { ...EMPTY_INSIGHTS.speed, measured: 9, median_ms: 1_400, waits: [0, 0, 9] } }))
      .toMatchObject({ places: 'Mostly code', speed: '1.4 s', habits: '' });
  });

  it('leaves the wait out when no log says how long it took, and says when a cost is partial', () => {
    const usage = (provider: string, model: string) => ({ provider, model, task: 'transcription', audio_ms: 3_600_000, input_chars: 0, output_chars: 0, calls: 1 }) as never;
    const body = (providers: never[]) => {
      const data = payload({ totals: totals({ words_in_range: 1_284, total_words: 1_284, total_transcriptions: 7 }), daily: week.map((d) => day(d, 180)), speed: { ...EMPTY_INSIGHTS.speed, measured: 7 }, providers });
      return text(render(Overview, { props: { data, metric: 'words', rows: overviewRows(data, null, (name) => name), rangeText: 'the last 7 days', placeName: (name: string) => name, onmetric: () => {}, onopen: () => {} } }).body);
    };
    expect(body([usage('groq', 'whisper-large-v3')])).not.toContain('Usual wait');
    expect(body([usage('groq', 'whisper-large-v3')])).not.toContain('no known price');
    expect(body([usage('groq', 'whisper-large-v3'), usage('custom', 'unlisted')])).toContain('Models with no known price are left out.');
  });

  it('calls it free only when no price is missing', () => {
    const usage = (provider: string, model: string) => ({ provider, model, task: 'transcription', audio_ms: 60_000, input_chars: 0, output_chars: 0, calls: 1 }) as never;
    const speed = (providers: never[]) => overviewRows(payload({ providers }), null, (name) => name).find((row) => row.tab === 'speed')?.value;
    expect(speed([usage('local', 'parakeet')])).toBe('free');
    expect(speed([usage('local', 'parakeet'), usage('custom', 'unlisted')])).toBe('');
    expect(speed([usage('groq', 'whisper-large-v3'), usage('custom', 'unlisted')])).toMatch(/^about/);
  });

  it('puts the time and cost of one model on one line', () => {
    const speed = { provider: 'groq', model: 'whisper', task: 'transcription', median_ms: 400, runs: 3 } as never;
    const usage = (model: string) => ({ provider: 'groq', model, task: 'transcription', cost: 0.01 }) as never;
    expect(modelRows([speed], [usage('whisper'), usage('older')]).map((row) => [row.model, row.median_ms, row.usage?.cost])).toEqual([['whisper', 400, 0.01], ['older', null, 0.01]]);
  });

  it('shows small amounts in cents', () => {
    expect([0.771, 0.0011, 0.00001].map(money)).toEqual(['77¢', '0.11¢', 'Under 0.01¢']);
  });
});

describe('PlacesTab', () => {
  const contexts = [{ id: 1, name: 'Everywhere', icon: null, is_everywhere: true }, { id: 2, name: 'Coding', icon: 'code' }] as unknown as Context[];

  it('lists known groups as filters and leaves the rest unclickable', () => {
    const data = payload({
      totals: totals({ words_in_range: 100, total_transcriptions: 4 }),
      contexts: [{ context_id: 2, words: 60, transcriptions: 2 }],
    });
    const { body } = render(PlacesTab, { props: { data, contexts, placeName: (name: string) => name, oncontext: () => {} } });
    expect(text(body)).toContain('Coding');
    expect(text(body)).toContain('No group');
    expect(body.match(/<button/g)).toHaveLength(1);
  });

  it('says which dictations the ranking cannot see', () => {
    const data = payload({
      totals: totals({ words_in_range: 100, total_transcriptions: 50 }),
      places: { top: [{ name: 'code', kind: 'app', words: 80, transcriptions: 40, speaking_ms: 1_000, prev_words: 0 }], count: 1, dictations: 38, unknown: 2, prev_comparable: false },
    });
    const body = text(render(PlacesTab, { props: { data, contexts, placeName: (name: string) => name, oncontext: () => {} } }).body);
    expect(body).toContain('Not counted: 10 deleted and 2 without a known app.');
    expect(body).not.toContain('Change');
  });
});

describe('WordsTab', () => {
  const words = (cleanup: Partial<InsightsPayload['cleanup']>, dictations = 5) => text(render(WordsTab, {
    props: { data: payload({ totals: totals({ total_transcriptions: dictations }), cleanup: { ...EMPTY_INSIGHTS.cleanup, ...cleanup } }), contextName: () => null, onadded: () => {}, details: true },
  }).body);

  it('marks partial counts as minimums', () => {
    expect(words({ raw_words: 100, clean_words: 90, vocabulary_replacements: 3, activity_incomplete: true, activity_tracked_dictations: 4 })).toContain('at least');
  });

  it('separates deleted and partly deleted text from an empty period', () => {
    expect(words({ text_dictations: 0 })).toContain('The text from this period is gone');
    // One dictation of fifty missing still qualifies the comparison.
    expect(words({ raw_words: 520, clean_words: 498, text_dictations: 49 }, 50)).toContain('From the 49 dictations whose text is still in your history');
    expect(words({ raw_words: 520, clean_words: 498, text_dictations: 50 }, 50)).not.toContain('still in your history');
    expect(words({ text_dictations: undefined })).toContain('Nothing to compare in this period yet');
  });
});

describe('ActivityChart with GitHub', () => {
  const github = (source: GithubSnapshot['source']): GithubSnapshot => ({
    source, username: 'fixture-user', fetched_at: 1, start_day: week[0], end_day: week[6], utc_offset: 0,
    complete: true, warning: null, daily: [{ day: week[0], commits: 3 }, { day: week[1], commits: 0 }],
  });

  it.each(['contributions', 'public_commits'] as const)('names %s and says it has its own scale', (source) => {
    const { body } = render(ActivityChart, { props: { daily: week.map((d) => day(d, 200)), metric: 'words', github: github(source), rangeText: 'the last 7 days' } });
    expect(text(body)).toContain(source === 'contributions' ? 'Contributions, own scale' : 'Public commits, own scale');
    expect(body).toContain('on a separate scale');
  });

  it('draws no legend without GitHub', () => {
    const { body } = render(ActivityChart, { props: { daily: week.map((d) => day(d, 200)), metric: 'words', rangeText: 'the last 7 days' } });
    expect(body).not.toContain('chart-legend');
  });
});

describe('results kept between visits', () => {
  beforeEach(resetInsightsSessionForTests);

  it('keeps each range and group apart and drops the oldest', () => {
    rememberInsights(30, null, payload({ range_days: 30 }));
    rememberInsights(30, 4, payload({ context_id: 4 }));
    expect(cachedInsights(30, null)?.context_id).toBeNull();
    expect(cachedInsights(30, 4)?.context_id).toBe(4);
    expect(cachedInsights(7, null)).toBeNull();
    for (let id = 10; id < 16; id++) rememberInsights(7, id, payload({ context_id: id }));
    expect(cachedInsights(30, null)).toBeNull();
  });

  it('forgets every result once history was deleted, and tells an open page', () => {
    const before = { ...historyChanges };
    rememberInsights(30, null, payload({ range_days: 30 }));
    forgetInsights();
    expect(cachedInsights(30, null)).toBeNull();
    expect(historyChanges).toEqual({ count: before.count + 1, deletions: before.deletions + 1 });
  });
});
