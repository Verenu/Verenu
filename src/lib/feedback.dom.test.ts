// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const open = vi.hoisted(() => vi.fn());
const form = vi.hoisted(() => ({ url: 'https://forms.example/survey' }));

vi.mock('@tauri-apps/plugin-shell', () => ({ open }));
vi.mock('./tauri', async (original) => ({
  ...(await original<typeof import('./tauri')>()),
  invoke: async () => null,
}));
vi.mock('./feedback', async (original) => {
  const actual = await original<typeof import('./feedback')>();
  return { ...actual, feedbackUrl: (version: string) => actual.feedbackUrl(version, form.url, 'Linux') };
});

import AboutSection from './components/settings/AboutSection.svelte';
import HistoryList from './views/home/HistoryList.svelte';
import { appStore } from './stores';

const LINK = 'https://forms.example/survey?app_version=1.2.3&os=Linux';
const failed = { created_at: '2026-11-03T12:00:00Z' };

function renderHistory(props: Record<string, unknown> = {}) {
  render(HistoryList, {
    props: {
      recents: [], failedEntry: failed, cancelledEntry: null, loading: false, hasMoreHistory: false,
      loadingMore: false, retrying: false, resumingCancelled: false, copiedId: null, keyLabels: [],
      onRetry: () => {}, onContinueCancelled: () => {}, onDismissCancelled: () => {},
      onLoadOlder: () => {}, onCopy: () => {}, ...props,
    } as never,
  });
}

beforeEach(() => {
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null } as unknown as Animation;
  };
  open.mockReset();
  form.url = 'https://forms.example/survey';
  appStore.appVersion = '1.2.3';
});
afterEach(cleanup);

describe('feedback buttons', () => {
  it('opens the form from Settings', async () => {
    render(AboutSection, { appVersion: '1.2.3' });
    await fireEvent.click(screen.getByRole('button', { name: 'Send feedback' }));
    await waitFor(() => expect(open).toHaveBeenCalledWith(LINK));
  });

  it('opens the form from a failed dictation without disturbing Retry', async () => {
    const onRetry = vi.fn();
    renderHistory({ onRetry });
    await fireEvent.click(screen.getByRole('button', { name: 'Report this problem' }));
    await waitFor(() => expect(open).toHaveBeenCalledWith(LINK));
    expect(onRetry).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
  });

  it('includes an app version that loads after the failed dictation is shown', async () => {
    appStore.appVersion = '';
    renderHistory();
    appStore.appVersion = '1.2.3';
    await fireEvent.click(screen.getByRole('button', { name: 'Report this problem' }));
    await waitFor(() => expect(open).toHaveBeenCalledWith(LINK));
  });

  it('does not offer a report for a cancelled dictation', () => {
    renderHistory({ failedEntry: null, cancelledEntry: failed });
    expect(screen.queryByRole('button', { name: 'Report this problem' })).toBeNull();
  });

  it('is hidden everywhere without a form', () => {
    form.url = '';
    render(AboutSection, { appVersion: '1.2.3' });
    renderHistory();
    expect(screen.queryByRole('button', { name: 'Send feedback' })).toBeNull();
    expect(document.querySelector('[data-setting-target="about-feedback"]')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Report this problem' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy();
  });
});
