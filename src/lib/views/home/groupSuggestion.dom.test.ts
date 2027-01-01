// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { invoke, listeners } = vi.hoisted(() => ({ invoke: vi.fn(), listeners: new Map<string, (event: { payload: unknown }) => void>() }));
vi.mock('../../tauri', () => ({
  invoke, emit: vi.fn(),
  listen: async (event: string, heard: (event: { payload: unknown }) => void) => { listeners.set(event, heard); return () => listeners.delete(event); },
}));
import { contextsStore, deleteContext } from '../../contextsStore.svelte';
import { goTab, phone } from '../../phone/phone.svelte';
import { appStore } from '../../stores';
import GroupSuggestion from './GroupSuggestion.svelte';
import { dictation } from './dictationPhase.svelte';

const everywhere = { id: 1, name: 'Everywhere', is_everywhere: true };
let contexts: { id: number; name: string; is_everywhere: boolean; cleanup_intensity?: string }[];
let settings: Record<string, unknown>;
let usage: { had_groups: boolean; dictating: boolean; places: unknown[] };
let failOn: string;
let focused: boolean;

const settle = () => vi.advanceTimersByTimeAsync(50);
const title = () => screen.queryByRole('heading', { name: /own style\?$/ })?.textContent ?? null;
const button = (name: string) => screen.getByRole('button', { name });
const show = async (props: { blocked?: boolean } = {}) => {
  const view = render(GroupSuggestion, { blocked: false, ...props });
  await settle();
  return view;
};

describe('GroupSuggestion', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    Element.prototype.animate = () => ({ cancel() {}, set onfinish(done: () => void) { queueMicrotask(done); } }) as unknown as Animation;
    contexts = [everywhere];
    settings = {};
    usage = { had_groups: false, dictating: false, places: [{ app_name: 'chrome', website_domain: 'mail.google.com', dictations: 4 }, { app_name: 'code', website_domain: null, dictations: 3 }] };
    failOn = '';
    focused = true;
    vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
    contextsStore.loaded = false;
    contextsStore.contexts = [];
    appStore.legacyFeaturesEnabled = false;
    appStore.currentPage = 'home';
    dictation.phase = 'ready';
    phone.on = false;
    invoke.mockReset().mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
      if (command === failOn) throw new Error('synthetic failure');
      switch (command) {
        case 'get_group_suggestion_usage': return usage;
        case 'get_all_settings': return { ...settings };
        case 'get_setting': return settings[args.key as string] ?? null;
        case 'save_setting': settings[args.key as string] = args.value; return null;
        case 'get_contexts': return [...contexts];
        case 'add_suggested_groups': {
          if (contexts.length > 1) return null;
          const made = (args.groups as { name: string }[]).map(({ name }, n) => ({ id: n + 2, name, is_everywhere: false }));
          contexts.push(...made);
          return made.map(({ id }) => id);
        }
        case 'delete_context': contexts = contexts.filter(({ id }) => id !== args.contextId); return null;
        case 'get_app_icon': case 'get_site_icon': return null;
        default: return [];
      }
    });
  });
  afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.useRealTimers(); });

  it('offers fitting groups, adds them with one click, and takes them back', async () => {
    await show();
    expect(title()).toBe('Give email and code their own style?');
    expect(settings.group_suggestion_shown_at).toBe(new Date(Date.now() - 50).toISOString());
    await fireEvent.click(button('Add both'));
    await settle();
    expect(contexts.map(({ name }) => name)).toEqual(['Everywhere', 'Email', 'Code']);
    expect(screen.getByRole('status').textContent).toContain('Email and Code added. They start with your next dictation in Gmail or VS Code.');
    expect(settings.group_suggestion_done).toBe(true);
    await fireEvent.click(button('Undo'));
    await settle();
    expect(contexts).toEqual([everywhere]);
    expect(title()).toBeNull();
    expect(screen.getByText('Email and Code removed.')).toBeTruthy();
  });

  it('shows the real logo, and asks for no other icon online', async () => {
    usage.places.push({ app_name: 'chrome', website_domain: 'keep.google.com', dictations: 3 });
    await show();
    expect(document.querySelector<HTMLImageElement>('[aria-label="Email"] img')?.src).toMatch(/gmail|svg/);
    expect(invoke.mock.calls.filter(([command]) => command === 'get_site_icon').map(([, args]) => args)).toEqual([{ domain: 'keep.google.com', savedOnly: true }]);
  });

  it('leaves one out, and takes it in again', async () => {
    await show();
    const code = screen.getByRole('checkbox', { name: 'Add Code' });
    await fireEvent.click(code);
    expect(button('Add Email')).toBeTruthy();
    await fireEvent.click(code);
    expect(button('Add both')).toBeTruthy();
    await fireEvent.click(code);
    await fireEvent.click(button('Add Email'));
    await settle();
    expect(contexts.map(({ name }) => name)).toEqual(['Everywhere', 'Email']);
  });

  it('adds nothing when all are unchecked', async () => {
    await show();
    for (const box of screen.getAllByRole('checkbox')) await fireEvent.click(box);
    expect((button('Add') as HTMLButtonElement).disabled).toBe(true);
  });

  it('takes no for an answer, and can take the no back', async () => {
    const first = await show();
    await fireEvent.click(button('No thanks'));
    await settle();
    expect(title()).toBeNull();
    expect(settings.group_suggestion_done).toBe(true);
    await fireEvent.click(button('Undo'));
    await settle();
    expect(title()).not.toBeNull();
    expect(settings.group_suggestion_done).toBe(false);
    await fireEvent.click(button('No thanks'));
    await vi.advanceTimersByTimeAsync(9000);
    expect(screen.queryByText(/No groups added/)).toBeNull();
    first.unmount();
    await show();
    expect(title()).toBeNull();
  });

  it('comes back whole when Undo is faster than its way out', async () => {
    await show();
    Element.prototype.animate = () => ({ cancel() {}, currentTime: 0, set onfinish(_done: () => void) {} }) as unknown as Animation;
    await fireEvent.click(button('No thanks'));
    const card = document.querySelector<HTMLElement>('.suggestion')!;
    expect(card.classList.contains('leaving')).toBe(true);
    await fireEvent.click(button('Undo'));
    await settle();
    expect(document.querySelector('.suggestion')).toBe(card);
    expect(card.classList.contains('leaving')).toBe(false);
    expect(card.inert).toBe(false);
    await fireEvent.click(button('No thanks'));
    await settle();
    expect(card.classList.contains('leaving')).toBe(true);
  });

  it.each([
    ['someone who has or had groups', () => { usage.had_groups = true; }],
    ['someone who answered before', () => { settings.group_suggestion_done = true; }],
    ['someone with cleanup off', () => { settings.cleanup_enabled = false; }],
    ['someone on Basic', () => { settings.cleanup_intensity = 'rules'; }],
    ['someone whose Everywhere group is off', () => { contexts = [{ ...everywhere, cleanup_intensity: 'none' }]; }],
    ['someone on the legacy pages', () => { appStore.legacyFeaturesEnabled = true; }],
    ['someone who just started', () => { usage.places = [{ app_name: 'code', website_domain: null, dictations: 4 }]; }],
  ])('offers nothing to %s', async (_who, set) => {
    set();
    await show();
    expect(title()).toBeNull();
    expect(settings.group_suggestion_shown_at).toBeUndefined();
  });

  it('ends by itself after a week', async () => {
    settings.group_suggestion_shown_at = new Date(Date.now() - 8 * 86_400_000).toISOString();
    await show();
    expect(title()).toBeNull();
    expect(settings.group_suggestion_done).toBe(true);
  });

  it('leaves on time when the card stays open', async () => {
    await show();
    expect(title()).not.toBeNull();
    await vi.advanceTimersByTimeAsync(7 * 86_400_000);
    expect(title()).toBeNull();
    expect(settings.group_suggestion_done).toBe(true);
  });

  it('does not come back from Undo once the week is over', async () => {
    await show();
    await vi.advanceTimersByTimeAsync(7 * 86_400_000 - 2000);
    await fireEvent.click(button('No thanks'));
    await vi.advanceTimersByTimeAsync(4000);
    await fireEvent.click(button('Undo'));
    await settle();
    expect(title()).toBeNull();
    expect(settings.group_suggestion_done).toBe(true);
  });

  it('waits for messages and the end of a dictation', async () => {
    dictation.phase = 'listening';
    const view = await show({ blocked: true });
    expect(title()).toBeNull();
    await view.rerender({ blocked: false });
    await settle();
    expect(title()).toBeNull();
    dictation.phase = 'ready';
    await settle();
    expect(title()).not.toBeNull();
    // Once it is there, the next dictation does not move the page.
    dictation.phase = 'listening';
    await settle();
    expect(title()).not.toBeNull();
  });

  it('does not come up under the pointer while Home is in use', async () => {
    const { places } = usage;
    usage.places = [];
    await show();
    usage.places = places;
    listeners.get('verenu:transcribed')!({ payload: {} });
    await settle();
    expect(title()).toBeNull();
    // Another app has the focus, and the backend is still finishing that dictation.
    focused = false;
    usage.dictating = true;
    listeners.get('verenu:transcribed')!({ payload: {} });
    await settle();
    expect(title()).toBeNull();
    usage.dictating = false;
    await vi.advanceTimersByTimeAsync(900);
    expect(title()).not.toBeNull();
  });

  it('stays away when the focus comes back while it still checks', async () => {
    const { places } = usage;
    usage.places = [];
    await show();
    usage.places = places;
    focused = false;
    listeners.get('verenu:transcribed')!({ payload: {} });
    focused = true;
    await settle();
    expect(title()).toBeNull();
  });

  it('can still be taken back after a look at the new groups on a phone', async () => {
    phone.on = true;
    await show();
    await fireEvent.click(button('Add both'));
    await settle();
    await fireEvent.click(button('See groups'));
    await settle();
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
    goTab('home');
    await settle();
    await fireEvent.click(button('See groups'));
    await settle();
    await deleteContext(3);
    goTab('home');
    await settle();
    await fireEvent.click(button('Undo'));
    await settle();
    expect(contexts).toEqual([everywhere]);
  });

  it('keeps Undo on a phone only until they move on', async () => {
    phone.on = true;
    await show();
    await fireEvent.click(button('Add both'));
    await settle();
    goTab('contexts');
    await settle();
    goTab('home');
    await settle();
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
  });

  it('leaves when a group of their own appears', async () => {
    await show();
    contextsStore.contexts = [...contextsStore.contexts, { id: 9, name: 'Mine', is_everywhere: false } as never];
    await settle();
    expect(title()).toBeNull();
  });

  it('checks for a dictation when the card is about to appear, not before', async () => {
    const view = await show({ blocked: true });
    // The main window hears nothing about the pill, so only the backend knows.
    usage.dictating = true;
    await view.rerender({ blocked: false });
    await settle();
    expect(title()).toBeNull();
    focused = false;
    usage.dictating = false;
    await vi.advanceTimersByTimeAsync(900);
    expect(title()).not.toBeNull();
  });

  it('leaves when another device answered', async () => {
    await show();
    settings.group_suggestion_done = true;
    listeners.get('verenu:sync-data-changed')!({ payload: { tables: [] } });
    await settle();
    expect(title()).toBeNull();
  });

  it.each([
    ['another device answered', () => { settings.group_suggestion_done = true; }],
    ['the week is over', () => { settings.group_suggestion_shown_at = new Date(Date.now() - 8 * 86_400_000).toISOString(); }],
  ])('adds nothing from an open card once %s', async (_why, change) => {
    await show();
    change();
    await fireEvent.click(button('Add both'));
    await settle();
    expect(contexts).toEqual([everywhere]);
    expect(title()).toBeNull();
    expect(screen.getByText('No groups added. This offer has ended.')).toBeTruthy();
  });

  it('says what went wrong and can be tried again', async () => {
    await show();
    failOn = 'add_suggested_groups';
    await fireEvent.click(button('Add both'));
    await settle();
    expect(screen.getByRole('alert')).toBeTruthy();
    expect(contexts).toEqual([everywhere]);
    expect(title()).not.toBeNull();
    failOn = '';
    await fireEvent.click(button('Add both'));
    await settle();
    expect(contexts).toHaveLength(3);
  });
});
