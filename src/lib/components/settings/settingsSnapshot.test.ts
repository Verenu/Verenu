import { describe, expect, it, vi } from 'vitest';
import { booleanSettingHandler } from '../../settings';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('../../tauri', () => ({ invoke }));

describe('boolean setting saves', () => {
  it.each([true, false])('shows %s immediately, then rolls back and marks failure on rejection', async value => {
    const update = vi.fn(), failed = vi.fn();
    const error = new Error('settings unavailable');
    const log = vi.spyOn(console, 'error').mockImplementation(() => {});
    invoke.mockRejectedValueOnce(error);
    const pending = booleanSettingHandler('noise_reduction', update, failed)(value);
    expect(update).toHaveBeenNthCalledWith(1, value);
    await pending;
    expect(update).toHaveBeenNthCalledWith(2, !value);
    expect(failed).toHaveBeenCalledOnce();
    expect(log).toHaveBeenCalledWith('save noise_reduction failed:', error);
    log.mockRestore();
  });

  it('keeps the optimistic value when persistence succeeds', async () => {
    invoke.mockResolvedValueOnce(undefined);
    const update = vi.fn(), failed = vi.fn();
    await booleanSettingHandler('mute_audio', update, failed)(true);
    expect(update).toHaveBeenCalledExactlyOnceWith(true);
    expect(failed).not.toHaveBeenCalled();
    expect(invoke).toHaveBeenLastCalledWith('save_setting', {key:'mute_audio',value:true});
  });
});
