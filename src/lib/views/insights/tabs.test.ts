import { render } from 'svelte/server';
import { beforeEach, describe, expect, it } from 'vitest';
import type { Context } from '../../stores';
import ActivityChart from './ActivityChart.svelte';
import type { GithubSnapshot } from './github';
import HabitsTab from './HabitsTab.svelte';
import KeyFigures from './KeyFigures.svelte';
import PlacesTab from './PlacesTab.svelte';
import Recap from './Recap.svelte';
import { cachedInsights, rememberInsights, resetInsightsSessionForTests } from './session.svelte';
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

describe('Recap', () => {
  const recap = (patch: Partial<InsightsPayload>) => text(render(Recap, { props: { data: payload(patch) } }).body);

  it('compares with the period before, but never for all time', () => {
    const both = totals({ words_in_range: 4_000, words_prev_range: 100 });
    expect(recap({ totals: both })).toContain('40×');
    expect(recap({ totals: both, range_days: 0 })).not.toContain('40×');
  });

  it('leaves out time saved when there is none to speak of', () => {
    const small = recap({ totals: totals({ words_in_range: 12, total_speaking_ms: 6_000 }) });
    expect(small).toContain('12 words');
    expect(small).not.toContain('typing');
  });
});

describe('KeyFigures', () => {
  it('says so when pace was never measured', () => {
    expect(text(render(KeyFigures, { props: { data: payload({ daily: week.map((d) => day(d, 2)) }) } }).body)).toContain('Not measured yet');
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
      places: { top: [{ name: 'code', kind: 'app', words: 80, transcriptions: 40, speaking_ms: 1_000, prev_words: 0 }], count: 1, dictations: 40, prev_comparable: false },
    });
    const body = text(render(PlacesTab, { props: { data, contexts, placeName: (name: string) => name, oncontext: () => {} } }).body);
    expect(body).toContain('Covers the 40 dictations still in your history');
    expect(body).not.toContain('Change');
  });
});

describe('WordsTab', () => {
  const words = (cleanup: Partial<InsightsPayload['cleanup']>, dictations = 5) => text(render(WordsTab, {
    props: { data: payload({ totals: totals({ total_transcriptions: dictations }), cleanup: { ...EMPTY_INSIGHTS.cleanup, ...cleanup } }), contextName: () => null, onadded: () => {} },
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
    const { body } = render(ActivityChart, { props: { daily: week.map((d) => day(d, 200)), metric: 'words', onmetric: () => {}, github: github(source), rangeText: 'the last 7 days' } });
    expect(text(body)).toContain(source === 'contributions' ? 'Contributions, own scale' : 'Public commits, own scale');
    expect(body).toContain('on a separate scale');
  });

  it('draws no legend without GitHub', () => {
    const { body } = render(ActivityChart, { props: { daily: week.map((d) => day(d, 200)), metric: 'words', onmetric: () => {}, rangeText: 'the last 7 days' } });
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
});
