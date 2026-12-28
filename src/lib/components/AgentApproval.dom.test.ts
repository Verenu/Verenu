// @vitest-environment happy-dom
import { cleanup, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

let checks = 0;
let announce = () => {};
vi.mock('../tauri', () => ({
  invoke: async (command: string) => {
    if (command === 'agent_pending_request') checks += 1;
    return pending;
  },
  listen: async (event: string, handler: () => void) => {
    if (event === 'verenu:agent-request') announce = handler;
    return () => { announce = () => {}; };
  },
}));
import AgentApproval from './AgentApproval.svelte';

let pending: { code: string; id: string; persistent: boolean } | null = null;
let hidden = false;
const synthetic = { code: 'A1B2C3D4E5F6', id: 'synthetic-request', persistent: false };

function setHidden(value: boolean) {
  hidden = value;
  document.dispatchEvent(new Event('visibilitychange'));
}

beforeEach(() => {
  vi.useFakeTimers();
  checks = 0;
  pending = null;
  hidden = true;
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
  Element.prototype.animate = () => ({ cancel() {}, set onfinish(done: () => void) { queueMicrotask(done); } }) as unknown as Animation;
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it('asks the backend once, then stays quiet while the window is hidden', async () => {
  render(AgentApproval);
  await vi.advanceTimersByTimeAsync(0);
  const atStart = checks;
  expect(atStart).toBe(1);
  await vi.advanceTimersByTimeAsync(3_600_000);
  expect(checks).toBe(atStart);
});

it('shows an announced request at once while the window is hidden', async () => {
  render(AgentApproval);
  await vi.advanceTimersByTimeAsync(5000);
  pending = synthetic;
  announce();
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByRole('dialog').textContent).toContain(synthetic.code);
});

it('replaces a stale request with an announced one while the window is hidden', async () => {
  render(AgentApproval);
  pending = synthetic;
  announce();
  await vi.advanceTimersByTimeAsync(0);
  pending = { ...synthetic, id: 'synthetic-request-2', code: 'FFFFFFFFFFFF' };
  announce();
  await vi.advanceTimersByTimeAsync(500);
  const dialogs = screen.getAllByRole('dialog');
  expect(dialogs).toHaveLength(1);
  expect(dialogs[0].textContent).toContain('FFFFFFFFFFFF');
});

it('shows a request whose announcement was missed once the window appears', async () => {
  render(AgentApproval);
  await vi.advanceTimersByTimeAsync(5000);
  pending = synthetic;
  setHidden(false);
  await vi.advanceTimersByTimeAsync(0);
  expect(screen.getByRole('dialog').textContent).toContain(synthetic.code);
});

it('still notices requests and expiry within a second while the window is open', async () => {
  hidden = false;
  render(AgentApproval);
  await vi.advanceTimersByTimeAsync(5000);
  pending = synthetic;
  await vi.advanceTimersByTimeAsync(1000);
  expect(screen.queryByRole('dialog')).not.toBeNull();
  pending = null;
  await vi.advanceTimersByTimeAsync(2000);
  expect(screen.queryByRole('dialog')).toBeNull();
});
