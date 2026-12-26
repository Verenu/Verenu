// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('../../tauri', async (original) => ({ ...(await original<typeof import('../../tauri')>()), invoke }));

import { contextsStore } from '../../contextsStore.svelte';
import type { Context } from '../../stores';
import EditContextDialog from './EditContextDialog.svelte';
import NewContextDialog from './NewContextDialog.svelte';
import WhatItChanges from './WhatItChanges.svelte';

const group = (patch: Partial<Context> = {}) => ({
  id: 2, name: 'Work', icon: 'folder', color: null, is_everywhere: false, tone: null, cleanup_intensity: null,
  custom_instructions: 'Use dates like 3 May.', contextual_formatting_override: null, paste_in_chunks: false, t3_skill_mentions_disabled: false,
  ...patch,
}) as unknown as Context;
const saves = () => invoke.mock.calls.filter(([command]) => command === 'save_context_if_unchanged').map(([, args]) => args.updated);

beforeEach(() => {
  Element.prototype.animate = function () { return { cancel() {}, effect: null } as unknown as Animation; };
  contextsStore.contexts = [group(), group({ id: 3, name: 'Home', custom_instructions: null })];
  invoke.mockReset();
  invoke.mockImplementation(async (command: string, args: { updated: Context }) => command === 'save_context_if_unchanged' ? args.updated : null);
});
afterEach(cleanup);

describe('instructions', () => {
  const open = async () => {
    const view = render(WhatItChanges, { props: { context: contextsStore.contexts[0], onerror: () => {} } });
    await fireEvent.click(screen.getByRole('button', { name: /^Instructions/ }));
    return { view, box: screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Instructions' }) };
  };

  it('leaves a change made elsewhere alone when nothing was typed', async () => {
    const { view, box } = await open();
    contextsStore.contexts = [group({ custom_instructions: 'Synced from another device.' }), contextsStore.contexts[1]];
    await fireEvent.blur(box);
    view.unmount();
    expect(saves()).toEqual([]);
  });

  it('keeps what was typed when the save fails, and tries again', async () => {
    const { box } = await open();
    const answer = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command: string, args: { updated: Context }) => {
      if (command === 'save_context_if_unchanged') throw new Error('Storage is full');
      return command === 'get_contexts' ? contextsStore.contexts : answer(command, args);
    });
    await fireEvent.input(box, { target: { value: 'Short sentences.' } });
    await fireEvent.blur(box);
    await waitFor(() => expect(saves()).toHaveLength(1));
    await new Promise((done) => setTimeout(done, 20));
    expect(box.value).toBe('Short sentences.');
    invoke.mockImplementation(answer);
    await fireEvent.blur(box);
    await waitFor(() => expect(contextsStore.contexts[0]?.custom_instructions).toBe('Short sentences.'));
  });

  it('saves what was typed to its own group, even when another one is already open', async () => {
    const { view, box } = await open();
    await fireEvent.input(box, { target: { value: 'Short sentences.' } });
    await view.rerender({ context: contextsStore.contexts[1] });
    view.unmount();
    await waitFor(() => expect(saves()).toMatchObject([{ id: 2, custom_instructions: 'Short sentences.' }]));
  });
});

describe('editing a group', () => {
  it('sends only the name when only the name changed', async () => {
    render(EditContextDialog, { props: { context: contextsStore.contexts[0], onclose: () => {} } });
    contextsStore.contexts = [group({ icon: 'code' }), contextsStore.contexts[1]];
    await fireEvent.input(screen.getByLabelText('Context group name'), { target: { value: 'Office' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(saves()).toMatchObject([{ name: 'Office', icon: 'code' }]));
  });

  it('closes without saving when nothing changed', async () => {
    const onclose = vi.fn();
    render(EditContextDialog, { props: { context: contextsStore.contexts[0], onclose } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    expect(onclose).toHaveBeenCalledOnce();
    expect(saves()).toEqual([]);
  });
});

it('makes one group when Enter is pressed twice', async () => {
  invoke.mockImplementation((command: string) => command === 'create_context' ? new Promise(() => {}) : Promise.resolve(null));
  render(NewContextDialog, { props: { onclose: () => {}, onerror: () => {} } });
  const name = screen.getByLabelText('Context group name');
  await fireEvent.input(name, { target: { value: 'Notes' } });
  await fireEvent.keyDown(name, { key: 'Enter' });
  await fireEvent.keyDown(name, { key: 'Enter' });
  expect(invoke.mock.calls.filter(([command]) => command === 'create_context')).toHaveLength(1);
});
