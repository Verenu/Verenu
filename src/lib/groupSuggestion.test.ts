import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('./tauri', () => ({ invoke, emit: vi.fn(), listen: vi.fn(async () => () => {}) }));
import { CONTEXT_TEMPLATES } from './contextTemplates';
import { contextsStore } from './contextsStore.svelte';
import { addLabel, createSuggestedGroups, groupExample, groupNames, offerExpired, offerTitle, removeSuggestedGroups, startsIn, suggestGroups, type DictatedPlace } from './groupSuggestion';

const app = (app_name: string, dictations: number): DictatedPlace => ({ app_name, website_domain: null, dictations });
const site = (website_domain: string, dictations: number): DictatedPlace => ({ app_name: 'chrome', website_domain, dictations });
const names: Record<string, string> = { 'code.exe': 'Visual Studio Code', 'com.google.android.gm': 'Gmail', 'slack.exe': 'Slack', 'obsidian.exe': 'Obsidian' };
const name = (exe: string) => names[exe] ?? exe;
const suggest = (places: DictatedPlace[], tone = 'casual') => suggestGroups(places, tone, name);
const ids = (places: DictatedPlace[], tone?: string) => suggest(places, tone).map(({ template }) => template.id);

describe('suggestGroups', () => {
  it('waits for five dictations with three of a kind', () => {
    expect(ids([site('mail.google.com', 4)])).toEqual([]);
    expect(ids([site('mail.google.com', 2), app('code.exe', 2), app('calculator.exe', 9)])).toEqual([]);
    expect(ids([site('mail.google.com', 3), app('calculator.exe', 2)])).toEqual(['email']);
  });

  it('never offers Code to someone who only writes email', () => {
    expect(ids([site('mail.google.com', 40), app('com.google.android.gm', 3)])).toEqual(['email']);
  });

  it('puts the most used first and adds up places of one kind', () => {
    const groups = suggest([app('code.exe', 4), site('mail.google.com', 2), app('com.google.android.gm', 3)]);
    expect(groups.map(({ template }) => template.id)).toEqual(['email', 'code']);
    expect(groups[0].places.map(({ key }) => key)).toEqual(['site:mail.google.com', 'app:com.google.android.gm']);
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
    expect(offerTitle(both)).toBe('You dictate email and code. Write them differently?');
    expect(offerTitle(both.slice(0, 1))).toBe('You dictate email. Write it differently?');
    expect(offerTitle(all)).toBe('You dictate email, code, chat, and notes. Write them differently?');
    expect([addLabel(both.slice(0, 1)), addLabel(both), addLabel(all)]).toEqual(['Add Email', 'Add both', 'Add all 4']);
    expect(groupNames(all)).toBe('Email, Code, Chat, and Notes');
  });

  it('says where the groups start', () => {
    expect(startsIn(both.slice(0, 1))).toBe('It starts with your next dictation in Gmail.');
    expect(startsIn(both)).toBe('They start with your next dictation in Gmail or Visual Studio Code.');
    expect(startsIn(all.slice(0, 3))).toBe('They start with your next dictation in Gmail, Visual Studio Code, or Slack.');
    expect(startsIn(all)).toBe('They start with your next dictation in one of those places.');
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
  let contexts: { id: number; name: string; is_everywhere: boolean }[];
  let failOn = '';
  const groups = suggest([site('mail.google.com', 5), app('code.exe', 4)]);

  beforeEach(() => {
    vi.stubGlobal('window', new EventTarget());
    contexts = [{ id: 1, name: 'Everywhere', is_everywhere: true }];
    failOn = '';
    contextsStore.loaded = false;
    invoke.mockReset().mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
      if (command === failOn) throw new Error('synthetic failure');
      if (command === 'get_contexts') return [...contexts];
      if (command === 'create_context') {
        const made = { id: contexts.length + 1, name: String(args.name), is_everywhere: false };
        contexts.push(made);
        return made;
      }
      if (command === 'delete_context') contexts = contexts.filter(({ id }) => id !== args.contextId);
      if (command === 'assign_context_target') return { id: 1, context_id: args.contextId, executable: args.executable };
      if (command === 'assign_context_website') return { id: 1, context_id: args.contextId, domain: args.domain };
      return [];
    });
  });

  it('creates each group with its style and only the places that were used', async () => {
    const made = await createSuggestedGroups(groups);
    expect(made).toEqual([2, 3]);
    expect(invoke).toHaveBeenCalledWith('create_context', expect.objectContaining({ name: 'Email', tone: 'formal', cleanupIntensity: 'medium', customInstructions: groups[0].template.instructions }));
    expect(invoke).toHaveBeenCalledWith('assign_context_website', { contextId: 2, domain: 'mail.google.com' });
    expect(invoke).toHaveBeenCalledWith('assign_context_target', { contextId: 3, executable: 'code.exe', appName: 'Visual Studio Code', developer: null });
    await removeSuggestedGroups(made!);
    expect(contexts.map(({ name }) => name)).toEqual(['Everywhere']);
  });

  it('leaves nothing behind when one part fails', async () => {
    failOn = 'assign_context_target';
    await expect(createSuggestedGroups(groups)).rejects.toThrow('synthetic failure');
    expect(contexts.map(({ name }) => name)).toEqual(['Everywhere']);
  });

  it('adds nothing once there is a group of their own', async () => {
    contexts.push({ id: 2, name: 'Mine', is_everywhere: false });
    expect(await createSuggestedGroups(groups)).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith('create_context', expect.anything());
  });
});
