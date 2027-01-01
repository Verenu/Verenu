import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('./tauri', () => ({ invoke, emit: vi.fn(), listen: vi.fn(async () => () => {}) }));
import { CONTEXT_TEMPLATES } from './contextTemplates';
import { contextsStore } from './contextsStore.svelte';
import { addLabel, createSuggestedGroups, groupExample, groupNames, offerExpired, offerTitle, removeSuggestedGroups, startsIn, suggestGroups, type DictatedPlace } from './groupSuggestion';

const app = (app_name: string, dictations: number): DictatedPlace => ({ app_name, website_domain: null, dictations });
const site = (website_domain: string, dictations: number): DictatedPlace => ({ app_name: 'chrome', website_domain, dictations });
const suggest = (places: DictatedPlace[], tone = 'casual') => suggestGroups(places, tone);
const ids = (places: DictatedPlace[], tone?: string) => suggest(places, tone).map(({ template }) => template.id);

describe('suggestGroups', () => {
  it('waits for five dictations with three of a kind', () => {
    expect(ids([site('mail.google.com', 4)])).toEqual([]);
    expect(ids([site('mail.google.com', 2), app('code.exe', 2), app('calculator.exe', 9)])).toEqual([]);
    expect(ids([site('mail.google.com', 3), app('calculator.exe', 2)])).toEqual(['email']);
  });

  it('needs a habit, not three in two hundred', () => {
    expect(ids([site('mail.google.com', 150), app('code.exe', 9), app('calculator.exe', 41)])).toEqual(['email']);
    expect(ids([site('mail.google.com', 150), app('code.exe', 10), app('calculator.exe', 40)])).toEqual(['email', 'code']);
  });

  it('never offers Code to someone who only writes email', () => {
    expect(ids([site('mail.google.com', 40), app('com.google.android.gm', 3)])).toEqual(['email']);
  });

  it('puts the most used first and adds up places of one kind', () => {
    const groups = suggest([app('code.exe', 4), site('mail.google.com', 2), app('com.google.android.gm', 3)]);
    expect(groups.map(({ template }) => template.id)).toEqual(['email', 'code']);
    expect(groups[0].places.map(({ key }) => key)).toEqual(['app:com.google.android.gm', 'site:mail.google.com']);
  });

  it('targets a page, never the browser it is in', () => {
    expect(suggest([site('mail.google.com', 5)])[0].places).toEqual([{ kind: 'website', key: 'site:mail.google.com', label: 'Gmail', domain: 'mail.google.com' }]);
    expect(ids([app('chrome', 9), site('news.example.test', 9), site('constructor', 9), { app_name: null, website_domain: null, dictations: 9 }])).toEqual([]);
    // Two browsers on one page are one target.
    expect(suggest([site('mail.google.com', 3), { ...site('mail.google.com', 3), app_name: 'firefox' }])[0].places).toHaveLength(1);
  });

  it('skips Chat for someone who already writes very casually everywhere', () => {
    expect(ids([app('slack.exe', 6)], 'very_casual')).toEqual([]);
    expect(ids([app('slack.exe', 6)])).toEqual(['chat']);
  });

  it('knows every website the templates suggest', () => {
    for (const template of CONTEXT_TEMPLATES) for (const domain of template.sites) expect(ids([site(domain, 5)]), domain).toEqual([template.id]);
  });
});

describe('what the offer says', () => {
  const both = suggest([site('mail.google.com', 5), app('code.exe', 4)]);
  const all = suggest([site('mail.google.com', 5), app('code.exe', 4), app('slack.exe', 3), app('obsidian.exe', 3)]);

  it('names the kinds and counts the groups', () => {
    expect(offerTitle(both)).toBe('Give email and code their own style?');
    expect(offerTitle(both.slice(0, 1))).toBe('Give email its own style?');
    expect(offerTitle(all)).toBe('Give email, code, chat, and notes their own style?');
    expect([addLabel(both.slice(0, 1)), addLabel(both), addLabel(all)]).toEqual(['Add Email', 'Add both', 'Add all 4']);
    expect([addLabel([], 2), addLabel(both.slice(1), 2), addLabel(both, 4)]).toEqual(['Add', 'Add Code', 'Add 2 groups']);
    expect(groupNames(all)).toBe('Email, Code, Chat, and Notes');
  });

  it('says where the groups start', () => {
    expect(startsIn(both.slice(0, 1))).toBe('It starts with your next dictation in Gmail.');
    expect(startsIn(both)).toBe('They start with your next dictation in Gmail or VS Code.');
    expect(startsIn(all.slice(0, 3))).toBe('They start with your next dictation in Gmail, VS Code, or Slack.');
    expect(startsIn(all)).toBe('They start with your next dictation in Gmail, VS Code, or 2 more places.');
  });

  it('shows a difference for every group and tone', () => {
    for (const template of CONTEXT_TEMPLATES) for (const tone of ['very_casual', 'casual', 'formal']) {
      const { now, then } = groupExample(template, tone);
      if (!(template.id === 'chat' && tone === 'very_casual')) expect(now).not.toBe(then);
    }
    expect(groupExample(CONTEXT_TEMPLATES[0], 'something new').now).toBe(groupExample(CONTEXT_TEMPLATES[0], 'casual').now);
  });
});

describe('offerExpired', () => {
  it('ends a week after the offer was first shown', () => {
    const shown = '2026-01-01T00:00:00.000Z';
    expect(offerExpired(shown, Date.parse('2026-01-07T23:59:00Z'))).toBe(false);
    expect(offerExpired(shown, Date.parse('2026-01-08T00:00:00Z'))).toBe(true);
    expect(offerExpired(null)).toBe(false);
    expect(offerExpired('not a date')).toBe(false);
  });
});

describe('adding the groups', () => {
  const groups = suggest([site('mail.google.com', 5), app('code.exe', 4)]);

  beforeEach(() => {
    vi.stubGlobal('window', new EventTarget());
    contextsStore.loaded = false;
    invoke.mockReset().mockImplementation(async (command: string) => (command === 'add_suggested_groups' ? [2, 3] : []));
  });

  it('sends each group with its style and only the places that were used, in one call', async () => {
    expect(await createSuggestedGroups(groups)).toEqual([2, 3]);
    const [email, code] = groups.map(({ template }) => template);
    expect(invoke).toHaveBeenCalledWith('add_suggested_groups', { groups: [
      { name: 'Email', icon: 'pencil', tone: 'formal', cleanup_intensity: 'medium', custom_instructions: email.instructions, apps: [], websites: ['mail.google.com'] },
      { name: 'Code', icon: 'code', tone: 'casual', cleanup_intensity: 'light', custom_instructions: code.instructions, apps: [{ executable: 'code.exe', name: 'VS Code' }], websites: [] },
    ] });
  });

  it('keeps what is left to remove when a removal fails', async () => {
    invoke.mockImplementation(async (command: string, args?: { contextId?: number }) => { if (command === 'delete_context' && args?.contextId === 2) throw new Error('synthetic failure'); return command === 'get_contexts' ? [{ id: 2 }, { id: 3 }] : []; });
    const ids = [2, 3];
    await expect(removeSuggestedGroups(ids)).rejects.toThrow('synthetic failure');
    expect(ids).toEqual([2]);
  });
});
