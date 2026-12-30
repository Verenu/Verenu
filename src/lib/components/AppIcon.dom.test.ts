import { flushSync, mount, unmount } from 'svelte';
import { expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('../tauri', () => ({ invoke, listen: () => Promise.resolve(() => {}) }));

import { appBadges } from '../appBadges.svelte';
import AppIcon from './AppIcon.svelte';

const settle = async () => { await new Promise((resolve) => setTimeout(resolve, 0)); flushSync(); };

it('replaces the letter when another device sends the icon, and does not load it again after that', async () => {
  const icons: Record<string, string | null> = { 'com.example.clips': null };
  invoke.mockImplementation(async (_: string, { exe }: { exe: string }) => icons[exe]);
  const app = mount(AppIcon, { target: document.body, props: { exe: 'com.example.clips', label: 'Clips' } });
  await settle();
  expect(document.querySelector('.app-icon-fallback')?.textContent).toBe('C');

  icons['com.example.clips'] = 'data:image/png;base64,AAAA';
  appBadges.version += 1;
  flushSync();
  await settle();
  const shown = document.querySelector('img');
  expect(shown?.src).toBe('data:image/png;base64,AAAA');

  const calls = invoke.mock.calls.length;
  appBadges.version += 1;
  flushSync();
  expect(document.querySelector('img'), 'the icon must not flicker').toBe(shown);
  await settle();
  expect(invoke.mock.calls.length).toBe(calls);
  await unmount(app);
});
