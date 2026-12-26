// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const events = new Map<string, () => void>();
let windowVisible = true;
const invoke = vi.fn(async (command: string) => (command === 'check_provider_status' ? [] : null));

vi.mock('./tauri', () => ({
  invoke: (command: string) => invoke(command),
  isTauriRuntime: () => true,
  listen: async (event: string, handler: () => void) => {
    events.set(event, handler);
    return () => events.delete(event);
  },
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ isVisible: async () => windowVisible }) }));
vi.mock('./stores', () => ({ appStore: {} }));
vi.mock('./notifications', () => ({ ensureNotificationPermission: vi.fn(), isNotificationPermissionGranted: vi.fn() }));

import { startProviderStatusChecks } from './serviceStatus';

const MINUTE = 60_000;
const checks = () => invoke.mock.calls.filter(([command]) => command === 'check_global_message').length;
let stop: () => void;

beforeEach(async () => {
  vi.useFakeTimers();
  vi.spyOn(Math, 'random').mockReturnValue(0.5);
  windowVisible = true;
  invoke.mockClear();
  stop = startProviderStatusChecks();
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('service status polling', () => {
  it('checks at start, then every 30 minutes plus a random delay', async () => {
    expect(checks()).toBe(1);
    await vi.advanceTimersByTimeAsync(32 * MINUTE);
    expect(checks()).toBe(1);
    await vi.advanceTimersByTimeAsync(MINUTE);
    expect(checks()).toBe(2);
  });

  it('skips the tray while idle and catches up when the window opens', async () => {
    windowVisible = false;
    await vi.advanceTimersByTimeAsync(120 * MINUTE);
    expect(checks()).toBe(1);
    windowVisible = true;
    window.dispatchEvent(new Event('focus'));
    await vi.advanceTimersByTimeAsync(0);
    expect(checks()).toBe(2);
    window.dispatchEvent(new Event('focus'));
    await vi.advanceTimersByTimeAsync(0);
    expect(checks()).toBe(2);
  });

  it('keeps checking from the tray while the user is dictating', async () => {
    windowVisible = false;
    events.get('verenu:transcribed')!();
    await vi.advanceTimersByTimeAsync(33 * MINUTE);
    expect(checks()).toBe(2);
  });

  it('rechecks at once after a provider failure, even from the tray', async () => {
    windowVisible = false;
    events.get('verenu:recheck-provider-status')!();
    await vi.advanceTimersByTimeAsync(0);
    expect(checks()).toBe(2);
  });
});
