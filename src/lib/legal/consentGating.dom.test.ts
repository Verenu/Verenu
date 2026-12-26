// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.fn();
vi.mock('../tauri', async (original) => ({
  ...(await original<typeof import('../tauri')>()),
  invoke: (...a: unknown[]) => invoke(...a),
  isTauriRuntime: () => true,
}));
vi.mock('@tauri-apps/plugin-shell', () => ({ open: vi.fn() }));

import ConsentFlowDialog from './ConsentFlowDialog.svelte';
import PrivacySection from '../components/settings/PrivacySection.svelte';
import { downloadLocalModel } from '../localSttStore.svelte';
import { classifyIpcError } from '../errors';
import { consentFlow, consentStore, handleConsentError, loadConsent, requireConsent, resetConsentStoreForTests } from './consentStore.svelte';
import { isConsentRequiredError, type ConsentState, type ConsentStatus } from './consent';

function state(status: ConsentStatus): ConsentState {
  return { status, termsVersion: '2026-11-03', privacyVersion: '2026-11-03', acceptedAt: status === 'accepted' ? 1 : null, syncPending: false };
}

let current: ConsentState;
function backend(status: ConsentStatus) {
  current = state(status);
  invoke.mockImplementation(async (command: string, args?: { key?: string }) => {
    switch (command) {
      case 'get_consent_state': return current;
      case 'accept_legal': return (current = state('accepted'));
      case 'skip_legal': return (current = state('skipped'));
      case 'get_install_id': return 'inst-1';
      case 'get_all_settings': return { analytics_enabled: true, verenu_service_checks_enabled: true, beta_updates_enabled: false };
      case 'get_setting': return args?.key === 'beta_updates_enabled' ? false : null;
      case 'get_api_key_status': return {};
      case 'get_custom_providers': return [];
      default: return null;
    }
  });
}

const saved = (key: string, value: unknown) =>
  invoke.mock.calls.some(([c, a]) => c === 'save_setting' && a?.key === key && a?.value === value);
const called = (command: string) => invoke.mock.calls.some(([c]) => c === command);

beforeEach(() => {
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
  invoke.mockReset();
  resetConsentStoreForTests();
});
afterEach(cleanup);

type GatedCase = {
  feature: string;
  mount: () => void;
  control: () => HTMLElement;
  /** The hint copy that explains why the control is off. */
  hint: RegExp;
  /** True once the feature the user tapped is on. */
  enabled: () => boolean;
};

const CASES: GatedCase[] = [
  {
    feature: 'product analytics toggle',
    mount: () => render(PrivacySection),
    control: () => screen.getByRole('switch', { name: 'Share pseudonymous product analytics' }),
    hint: /Product analytics is off/,
    enabled: () => saved('analytics_enabled', true),
  },
  {
    feature: 'Verenu service checks toggle',
    mount: () => render(PrivacySection),
    control: () => screen.getByRole('switch', { name: 'Allow Verenu service checks' }),
    hint: /Service checks is off/,
    enabled: () => saved('verenu_service_checks_enabled', true),
  },
];

describe.each(CASES)('$feature after Skip', (c) => {
  async function mountSkipped() {
    backend('skipped');
    render(ConsentFlowDialog);
    c.mount();
    await loadConsent();
    await waitFor(() => expect(consentStore.state?.status).toBe('skipped'));
  }

  it('is disabled and explains why', async () => {
    await mountSkipped();
    await waitFor(() => expect(screen.getAllByText(c.hint).length).toBeGreaterThan(0));
    const control = c.control();
    expect(control.getAttribute('aria-disabled') === 'true' || control.classList.contains('consent-gated') || control.classList.contains('consent-dim')).toBe(true);
    expect(c.enabled()).toBe(false);
  });

  it('shows the Terms and Privacy dialog when tapped, and stays off until Accept', async () => {
    await mountSkipped();
    await fireEvent.click(c.control());
    expect(await screen.findByTestId('consent-flow')).toBeTruthy();
    expect(within(screen.getByTestId('consent-flow')).getByRole('link', { name: 'Terms of Service' })).toBeTruthy();
    expect(c.enabled()).toBe(false);
  });

  it('enables the tapped feature after Accept', async () => {
    await mountSkipped();
    await fireEvent.click(c.control());
    await fireEvent.click(await screen.findByRole('button', { name: 'Accept and continue' }));
    await waitFor(() => expect(consentStore.state?.status).toBe('accepted'));
    await waitFor(() => expect(screen.queryByTestId('consent-flow')).toBeNull());
    await waitFor(() => expect(c.enabled()).toBe(true));
  });

  it('leaves the feature off when the dialog is dismissed', async () => {
    await mountSkipped();
    await fireEvent.click(c.control());
    await fireEvent.click(await screen.findByRole('button', { name: 'Not now' }));
    await waitFor(() => expect(screen.queryByTestId('consent-flow')).toBeNull());
    expect(consentStore.state?.status).toBe('skipped');
    expect(called('accept_legal')).toBe(false);
    expect(c.enabled()).toBe(false);
  });
});

describe('local model downloads', () => {
  it('start after Skip without asking for the terms', async () => {
    backend('skipped');
    await loadConsent();
    expect(await downloadLocalModel('tiny')).toBe(true);
    expect(called('download_local_stt_model')).toBe(true);
    expect(consentFlow.open).toBe(false);
  });
});

describe('consent_required error', () => {
  it('is recognised from the backend code and the current message', () => {
    expect(isConsentRequiredError('consent_required')).toBe(true);
    expect(isConsentRequiredError(new Error('Accept the current Terms and Privacy Policy to use online features'))).toBe(true);
    expect(isConsentRequiredError('network timeout')).toBe(false);
  });

  it('classifies as consent-required so the toast offers Review terms', () => {
    expect(classifyIpcError('consent_required').kind).toBe('consent-required');
    expect(classifyIpcError('Accept the current Terms and Privacy Policy to use online features').kind).toBe('consent-required');
  });

  it('opens the accept dialog and retries the action after Accept', async () => {
    backend('skipped');
    render(ConsentFlowDialog);
    await loadConsent();
    const retry = vi.fn();
    expect(handleConsentError('consent_required', retry)).toBe(true);
    expect(await screen.findByTestId('consent-flow')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: 'Accept and continue' }));
    await waitFor(() => expect(retry).toHaveBeenCalledTimes(1));
    expect(handleConsentError('boom')).toBe(false);
  });

  it('requireConsent runs at once when accepted', async () => {
    backend('accepted');
    await loadConsent();
    const run = vi.fn();
    expect(requireConsent(run)).toBe(true);
    expect(run).toHaveBeenCalled();
  });
});
