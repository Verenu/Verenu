import { beforeEach, describe, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('./tauri', () => ipc);

import { connectT3, setSkillsExcluded, t3State, updateT3 } from './t3Store.svelte';

type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void; reject: (error: unknown) => void };
function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}
const status = (label: string | null) => ({
  minimumVersion: '0.1.16',
  skills: [],
  connection: label ? { id: 'c', label, version: '0.1.18', expiresAt: 4102444800, fetchedAt: 1, selectedCatalog: null, catalogs: [], error: null } : null,
});

describe('T3 store request ordering', () => {
  beforeEach(() => {
    ipc.invoke.mockReset();
    t3State.status = null;
    t3State.loading = false;
    t3State.connecting = false;
    t3State.error = '';
    t3State.notice = '';
  });

  it('keeps a successful connect when an older background read finishes later', async () => {
    const read = deferred<ReturnType<typeof status>>();
    const connect = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(read.promise).mockReturnValueOnce(connect.promise);
    const pending = updateT3('pull_t3_skills', { force: false }, { background: true });
    const paired = connectT3('https://synthetic.invalid/pair#token=synthetic');
    connect.resolve(status('Synthetic workstation'));
    await expect(paired).resolves.toBe(true);
    read.resolve(status(null));
    await pending;
    expect(t3State.status?.connection?.label).toBe('Synthetic workstation');
    expect(t3State.notice).toContain('Synthetic workstation');
  });

  it('applies a connect result even when a later poll finishes first', async () => {
    const connect = deferred<ReturnType<typeof status>>();
    const poll = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(connect.promise).mockReturnValueOnce(poll.promise);
    const paired = connectT3('https://synthetic.invalid/pair#token=synthetic');
    const pending = updateT3('pull_t3_skills', { force: false }, { background: true });
    poll.resolve(status(null));
    await pending;
    connect.resolve(status('Synthetic workstation'));
    await expect(paired).resolves.toBe(true);
    expect(t3State.status?.connection?.label).toBe('Synthetic workstation');
  });

  it('does not let an older read overwrite a newer applied result', async () => {
    const older = deferred<ReturnType<typeof status>>();
    const newer = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(older.promise).mockReturnValueOnce(newer.promise);
    const first = updateT3('get_t3_skills', undefined, { background: true });
    const second = updateT3('get_t3_skills', undefined, { background: true });
    newer.resolve(status('Newer'));
    await second;
    older.resolve(status('Older'));
    await first;
    expect(t3State.status?.connection?.label).toBe('Newer');
  });

  it('applies a pull after older and newer reads finish with stale status', async () => {
    const olderRead = deferred<ReturnType<typeof status>>();
    const pull = deferred<ReturnType<typeof status>>();
    const newerRead = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(olderRead.promise).mockReturnValueOnce(pull.promise).mockReturnValueOnce(newerRead.promise);
    const older = updateT3('get_t3_skills', undefined, { background: true });
    const refreshing = updateT3('pull_t3_skills', { force: true }, { background: true });
    const polling = updateT3('get_t3_skills', undefined, { background: true });
    newerRead.resolve(status('Stale catalog'));
    await polling;
    olderRead.resolve(status('Older catalog'));
    await older;
    pull.resolve(status('Refreshed catalog'));
    await refreshing;
    expect(t3State.status?.connection?.label).toBe('Refreshed catalog');
  });

  it('does not let an overlapping pull restore a disconnected connection', async () => {
    const pull = deferred<ReturnType<typeof status>>();
    const disconnect = deferred<ReturnType<typeof status>>();
    t3State.status = status('Old connection');
    ipc.invoke.mockReturnValueOnce(pull.promise).mockReturnValueOnce(disconnect.promise);
    const refreshing = updateT3('pull_t3_skills', { force: true }, { background: true });
    const removing = updateT3('disconnect_t3');
    disconnect.resolve(status(null));
    await removing;
    pull.resolve(status('Old connection'));
    await refreshing;
    expect(t3State.status?.connection).toBeNull();
  });

  it('ignores a stale poll started during pairing even when it finishes after pairing', async () => {
    const connect = deferred<ReturnType<typeof status>>();
    const poll = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(connect.promise).mockReturnValueOnce(poll.promise);
    const paired = connectT3('https://synthetic.invalid/pair#token=synthetic');
    const pending = updateT3('get_t3_skills', undefined, { background: true });
    connect.resolve(status('New pairing'));
    await paired;
    poll.resolve(status(null));
    await pending;
    expect(t3State.status?.connection?.label).toBe('New pairing');
  });

  it('shows loading only for foreground work and clears it after overlapping calls', async () => {
    const a = deferred<ReturnType<typeof status>>();
    const b = deferred<ReturnType<typeof status>>();
    ipc.invoke.mockReturnValueOnce(a.promise).mockReturnValueOnce(b.promise);
    const background = updateT3('get_t3_skills', undefined, { background: true });
    expect(t3State.loading).toBe(false);
    const foreground = updateT3('pull_t3_skills', { force: true });
    expect(t3State.loading).toBe(true);
    a.resolve(status('Synthetic'));
    await background;
    expect(t3State.loading).toBe(true);
    b.resolve(status('Synthetic'));
    await foreground;
    expect(t3State.loading).toBe(false);
  });

  it('reports a failed pairing as an error and clears the connecting state', async () => {
    ipc.invoke.mockRejectedValueOnce(new Error('synthetic failure'));
    await expect(connectT3('https://synthetic.invalid/pair#token=synthetic')).resolves.toBe(false);
    expect(t3State.connecting).toBe(false);
    expect(t3State.loading).toBe(false);
    expect(t3State.error).toBeTruthy();
    expect(t3State.notice).toBe('');
  });

  describe('skill exclusions', () => {
    const withSkills = (excludedSkills: string[]) => {
      const value = status('Synthetic workstation');
      return { ...value, connection: { ...value.connection!, excludedSkills } };
    };

    it('keeps a selection when an older pull finishes after the save resolved', async () => {
      t3State.status = withSkills([]);
      const pull = deferred<ReturnType<typeof withSkills>>();
      ipc.invoke.mockImplementation((command: string) =>
        command === 'pull_t3_skills' ? pull.promise : Promise.resolve(withSkills(['a'])),
      );
      const pulling = updateT3('pull_t3_skills', { force: true });
      await setSkillsExcluded(['a'], true);
      pull.resolve(withSkills([]));
      await pulling;
      expect(t3State.status?.connection?.excludedSkills).toEqual(['a']);
    });

    it('keeps a selection when a read started during the save finishes after it', async () => {
      t3State.status = withSkills([]);
      const save = deferred<ReturnType<typeof withSkills>>();
      const read = deferred<ReturnType<typeof withSkills>>();
      ipc.invoke.mockImplementation((command: string) =>
        command === 'set_t3_excluded_skills' ? save.promise : read.promise,
      );
      const saving = setSkillsExcluded(['a'], true);
      const reading = updateT3('get_t3_skills', undefined, { background: true });
      save.resolve(withSkills(['a']));
      await saving;
      read.resolve(withSkills([]));
      await reading;
      expect(t3State.status?.connection?.excludedSkills).toEqual(['a']);
    });

    it('restores the saved selection but keeps the error when saving fails', async () => {
      t3State.status = withSkills([]);
      ipc.invoke.mockImplementation((command: string) =>
        command === 'set_t3_excluded_skills' ? Promise.reject(new Error('disk full')) : Promise.resolve(withSkills([])),
      );
      await setSkillsExcluded(['a'], true);
      expect(t3State.status?.connection?.excludedSkills).toEqual([]);
      expect(t3State.error).not.toBe('');
    });
  });
});
